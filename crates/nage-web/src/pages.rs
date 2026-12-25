//! HTML pages on the askama base layout (SPEC 11, decision 50): the busy page, the pages of
//! milestone 2 slice 5 (decisions 105, 106, 110 and 112), whose handlers live in `setup`,
//! `login` and `account`, the pages of slice 6 (decisions 116 to 120): the home page and the
//! page for an unknown address, whose handlers live in `home` and `not_found`, and the account
//! pages of slice 7 (decisions 128 to 135): the list, the choice page, the create and change
//! forms, an account's page, the clash page and the confirmations (`AccountsPage`,
//! `NewWhatPage`, `AccountNewPage`, `AccountEditPage`, `AccountPage`, `AccountClashPage`,
//! `AccountConfirmPage`), whose handlers live in `accounts`; and since milestone 3 slice 0a the
//! page behind a person's name (`YouPage`, decision 278), whose handler lives in `you`. The
//! layout carries the shell on a page that knows who is signed in (decision 277): the rooms and
//! the person, in one block for a phone and one for a computer (decision 281); and a one-time
//! message at the top of the page that shows one. Every page keeps the title `Nage` (decision
//! 73).

use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use nage_core::accounts::{
    AccountBoxes, AccountId, BoxName, Clash, Kind, Sent, SentBoxes, SystemKey, Word,
};
use nage_core::chart::{
    AccountView, Chart, ChartLine, EditForm, NewForm, OpeningFact, Owner, TrailStep,
};
use nage_core::currency::Currency;
use nage_core::date::Date;
use nage_core::home::{GroupHeading, Home, Line};
use nage_core::money::MinorDigits;
use nage_core::sessions::SignedIn;
use nage_core::transactions::{OpeningBalance, OpeningClash, TransactionId};
use nage_core::users::{self, UserId};

use crate::assets;
use crate::theme::{self, Theme};

#[cfg(test)]
mod tests;

/// What the base layout holds: the content-hashed asset URLs it links (decision 46) with the
/// two icons of the mark, the palette the browser's choice names (the appearance switch), the
/// shell of a page that knows who is signed in (decision 277) and the one-time message of a
/// page that shows one (decision 117).
pub(crate) struct Layout {
    pub(crate) htmx_js: &'static str,
    pub(crate) app_css: &'static str,
    /// The browser-tab icon (SVG).
    pub(crate) icon_svg: &'static str,
    /// The home-screen icon (PNG, 180 by 180).
    pub(crate) icon_png: &'static str,
    /// The appearance in force for this browser: `data-theme` on the page's `html` element
    /// for Light or Dark, none for Automatic, and the choice marked as pressed on the page
    /// behind the name.
    pub(crate) theme: Theme,
    /// The rooms and the person, with the mark and Nage's name (decision 277). `Some` on the
    /// home page, the page behind the name, the change-password page, the page for an unknown
    /// address and every account page; `None` on the sign-in page, the set-up page and its
    /// closed page, the refusal pages and the busy page, which carry the mark and the name
    /// alone. None of them knows a signed-in user but one: the 422 page that refuses an
    /// appearance Nage does not offer (`theme::refused`) is answered only to a signed-in person,
    /// since `POST /theme` stands behind the session rule, and is still a refusal page without
    /// rooms (decisions 116, 124 and 125).
    pub(crate) shell: Option<Shell>,
    /// The trail at the top of a page of a place (decision 130): where the page stands, every
    /// step but the last a link back. Empty on the pages that have none; it stands before the
    /// message.
    pub(crate) trail: Vec<Crumb>,
    /// The one-time message, or the refusal of a form or an action, shown above the page's
    /// heading.
    pub(crate) message: Option<Message>,
}

impl Layout {
    /// The URLs of the embedded files and the appearance of the request being answered
    /// (`theme::current`), with no shell, no trail and no message.
    pub(crate) fn embedded() -> Self {
        Self {
            htmx_js: assets::linked("htmx.min.js"),
            app_css: assets::linked("app.css"),
            icon_svg: assets::linked("mark.svg"),
            icon_png: assets::linked("home-screen.png"),
            theme: theme::current(),
            shell: None,
            trail: Vec::new(),
            message: None,
        }
    }
}

/// A step of the trail (decision 130): its words, and the address it leads back to; the last
/// step, the page itself, leads nowhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Crumb {
    pub(crate) name: String,
    pub(crate) href: Option<String>,
}

/// The shell of a page that knows who is signed in (decision 277): on a phone the mark and
/// Nage's name with the person's initial at the top and a tab for each room at the bottom, on a
/// computer a rail with the mark and Nage's name, the rooms and, at its foot, the person's name
/// and the Sign out button, which posts to `/logout`. The page carries both, each in a block
/// marked for its device (`on-phone`, `on-computer`, decision 281). It lists only rooms that
/// exist (decision 268); a later room joins in its own slice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shell {
    /// The display name of the signed-in user.
    pub(crate) display_name: String,
    /// The person's colour, 1 to 6: the colour of the pill an account they own carries
    /// (decision 138, `SignedIn::colour`).
    pub(crate) colour: u8,
    /// What is in view, which the shell marks; `None` on the page for an unknown address.
    pub(crate) in_view: Option<InView>,
}

impl Shell {
    /// The shell of `signed_in` with `in_view` marked.
    pub(crate) fn of(signed_in: &SignedIn, in_view: Option<InView>) -> Self {
        Self {
            display_name: signed_in.user.display_name.clone(),
            colour: signed_in.colour,
            in_view,
        }
    }

    /// The person's initial as the core reads it from the display name
    /// ([`nage_core::users::initial`]): its first letter or digit as it is written, which the
    /// style file shows in capitals. `None` for a name that holds neither: the circle is then an
    /// empty element, in which the style file shows the person sign.
    pub(crate) fn initial(&self) -> Option<String> {
        users::initial(&self.display_name)
    }
}

/// What the shell marks as in view (decision 277).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InView {
    /// The room Home: `/`.
    Home,
    /// The room Accounts: `/accounts` and every account and opening-balance page.
    Accounts,
    /// The person's name or initial: `/account` and `/account/password`.
    Person,
}

/// A one-time message as a page shows it (decision 117).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    pub(crate) text: String,
    /// Whether the message says that something was not done (shown as an alert) rather than
    /// that it was (shown as a status).
    pub(crate) alert: bool,
}

/// The home page at `/` (decision 119): the day its balances are for, the Assets and
/// Liabilities sections with their totals, groups and account lines, and the Net worth line,
/// or the empty state in words. The template only renders the core's model (decision 120).
#[derive(Template)]
#[template(path = "home.html")]
pub(crate) struct HomePage {
    pub(crate) layout: Layout,
    pub(crate) home: Home,
}

impl HomePage {
    /// The day of the balances, which is today, as a page writes a day (decision 280).
    pub(crate) fn balances_day(&self) -> String {
        self.home.as_of.on_a_page(self.home.as_of)
    }
}

/// The page of the 404 for an address no route answers (decision 118): a heading, one line and
/// the button Home (decision 279). It never holds the address.
#[derive(Template)]
#[template(path = "not_found.html")]
pub(crate) struct NotFoundPage {
    pub(crate) layout: Layout,
    pub(crate) message: String,
}

/// The 503 busy page (SPEC 5.4, decision 53): a heading, one line that says when to try again and
/// the link Home, drawn as a button (decision 279). Answered by [`crate::AppError`], never by a
/// route of its own.
#[derive(Template)]
#[template(path = "busy.html")]
pub(crate) struct BusyPage {
    pub(crate) layout: Layout,
}

/// What the set-up form shows in its boxes (decision 105): on a refused form, everything that
/// was typed except the passwords, which are never written back into a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SetupView {
    pub(crate) book_name: String,
    /// The currency code selected in the list.
    pub(crate) currency: String,
    pub(crate) username: String,
    pub(crate) display_name: String,
    /// Whether the starter-chart tick box is ticked.
    pub(crate) starter_chart: bool,
}

/// The problems of a refused set-up form, each a line shown under its own box, all at once
/// (decision 105). What was not done and the count of the refused boxes stand at the top, in
/// the layout's message (decision 279).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SetupProblems {
    pub(crate) book_name: Option<String>,
    pub(crate) currency: Option<String>,
    pub(crate) username: Option<String>,
    pub(crate) display_name: Option<String>,
    pub(crate) password: Option<String>,
    pub(crate) password_again: Option<String>,
}

/// The set-up page (W1, decision 105): one plain form, a full-page POST to `/setup`.
#[derive(Template)]
#[template(path = "setup.html")]
pub(crate) struct SetupPage {
    pub(crate) layout: Layout,
    /// The currency table, for the list of codes.
    pub(crate) currencies: &'static [Currency],
    pub(crate) form: SetupView,
    pub(crate) problems: SetupProblems,
}

/// The page `/setup` answers with 404 once a user exists (decision 105): Nage is already set
/// up, one line and the button Sign in, which leads to the sign-in page.
#[derive(Template)]
#[template(path = "setup_closed.html")]
pub(crate) struct SetupClosedPage {
    pub(crate) layout: Layout,
    pub(crate) message: String,
}

/// The sign-in page (decision 106): Nage's name and never the book's. The one message of a
/// refused sign-in, or the wait of a paused one, is the layout's message, above the heading
/// (decision 279).
#[derive(Template)]
#[template(path = "login.html")]
pub(crate) struct LoginPage {
    pub(crate) layout: Layout,
    /// The username as typed, kept on a refused form.
    pub(crate) username: String,
    /// Where a sign-in leads, already checked: a path on this site, or empty for `/`.
    pub(crate) next: String,
}

/// The problems of a refused change of password, each a line under its own box (decision 112).
/// What was not done, with the count of the refused boxes or with the line of a refusal that
/// belongs to no box, stands at the top, in the layout's message (decision 279).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PasswordProblems {
    pub(crate) current: Option<String>,
    pub(crate) new: Option<String>,
    pub(crate) again: Option<String>,
}

/// The page behind a person's name at `/account` (decision 278): the display name as its
/// heading; one panel labelled You with the username, the Appearance group, whose form stands on
/// this page alone and returns to it (`back` is this page's address, written in the template and
/// never the request's text), and the line Change password; and Sign out in a phone's block,
/// since a computer's rail holds it (decision 281).
#[derive(Template)]
#[template(path = "you.html")]
pub(crate) struct YouPage {
    pub(crate) layout: Layout,
    /// Who is signed in: the name the pages show, and the one they sign in with.
    pub(crate) display_name: String,
    pub(crate) username: String,
}

/// The change-password page at `/account/password` (decisions 112 and 278): the trail of the
/// person and Change password, the current password and the new one twice, the yellow Save and
/// Cancel, which leads to the page behind the name. An accepted change leads there too, and that
/// page confirms it.
#[derive(Template)]
#[template(path = "password.html")]
pub(crate) struct PasswordPage {
    pub(crate) layout: Layout,
    pub(crate) problems: PasswordProblems,
}

impl PasswordPage {
    /// The form under `layout`, with the trail from the page behind the name, by the signed-in
    /// user's `display_name`, to Change password.
    pub(crate) fn new(mut layout: Layout, display_name: &str, problems: PasswordProblems) -> Self {
        layout.trail = vec![
            crumb(display_name, Some(String::from("/account"))),
            crumb("Change password", None),
        ];
        Self { layout, problems }
    }
}

/// A page that only refuses: the 403 of the Origin check and the 413 of the body limit
/// (decision 110), and the 422 of an appearance Nage does not offer (`theme`), each a heading,
/// one line and the button Home (decision 279).
#[derive(Template)]
#[template(path = "refusal.html")]
pub(crate) struct RefusalPage {
    pub(crate) layout: Layout,
    pub(crate) heading: &'static str,
    pub(crate) message: String,
}

/// The list of the chart at `/accounts` (decision 131): the one button, the day of the
/// balances, the five sections in three groups, and the way to show or hide the archived
/// accounts.
#[derive(Template)]
#[template(path = "accounts.html")]
pub(crate) struct AccountsPage {
    pub(crate) layout: Layout,
    pub(crate) chart: Chart,
}

impl AccountsPage {
    /// The list under `layout`, its shell marking Accounts; the list has no trail.
    pub(crate) fn new(layout: Layout, chart: Chart) -> Self {
        Self {
            layout: place_layout(layout, Vec::new()),
            chart,
        }
    }

    /// The day of the balances, which is today, as a page writes a day (decision 280).
    pub(crate) fn balances_day(&self) -> String {
        self.chart.as_of.on_a_page(self.chart.as_of)
    }
}

/// `layout` as a page of the place Accounts wears it (decision 130): its shell marking
/// Accounts as the room in view, and `trail` at the top.
pub(crate) fn place_layout(mut layout: Layout, trail: Vec<Crumb>) -> Layout {
    if let Some(shell) = layout.shell.as_mut() {
        shell.in_view = Some(InView::Accounts);
    }
    layout.trail = trail;
    layout
}

/// A step of the trail named `name`, leading to `href`, or the page itself for `None`.
pub(crate) fn crumb(name: &str, href: Option<String>) -> Crumb {
    Crumb {
        name: name.to_owned(),
        href,
    }
}

/// The trail of an account's page: Accounts, then each account that holds it, each a link,
/// then its own name, a link too when `last` names a further step (Change, Archive,
/// Unarchive), which ends the trail.
pub(crate) fn account_trail(
    steps: &[TrailStep],
    id: AccountId,
    name: &str,
    last: Option<&str>,
) -> Vec<Crumb> {
    let mut trail = vec![crumb("Accounts", Some(String::from("/accounts")))];
    for step in steps {
        trail.push(crumb(&step.name, Some(format!("/accounts/{}", step.id))));
    }
    match last {
        Some(last) => {
            trail.push(crumb(name, Some(format!("/accounts/{id}"))));
            trail.push(crumb(last, None));
        }
        None => trail.push(crumb(name, None)),
    }
    trail
}

/// The page "What do you want to add?" at `/accounts/new` (decision 132): four choices, each
/// leading to the create form of its section.
#[derive(Template)]
#[template(path = "account_new_what.html")]
pub(crate) struct NewWhatPage {
    pub(crate) layout: Layout,
}

impl NewWhatPage {
    /// The page under `layout`, with the trail Accounts, New.
    pub(crate) fn new(layout: Layout) -> Self {
        let trail = vec![
            crumb("Accounts", Some(String::from("/accounts"))),
            crumb("New", None),
        ];
        Self {
            layout: place_layout(layout, trail),
        }
    }
}

/// What an account form shows in its boxes: what was typed, or what is saved; `inside` and
/// `owner` as the lists send them (an account's number, and an empty owner for Joint).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AccountTyped {
    pub(crate) name: String,
    pub(crate) inside: String,
    pub(crate) owner: String,
}

/// The problems of a refused account form, each under its own box, all at once (decision 132,
/// the pause's P3): the core's [`nage_core::accounts::FormRefusals`] in the core's own words.
/// The line above the form is the layout's message, which also carries a refusal that belongs
/// to no box (the pause's P4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AccountProblems {
    pub(crate) name: Option<String>,
    pub(crate) inside: Option<String>,
    pub(crate) owner: Option<String>,
}

/// The create form of one section (decision 132): Name, Inside, and Owner under Assets and
/// Liabilities.
#[derive(Template)]
#[template(path = "account_new.html")]
pub(crate) struct AccountNewPage {
    pub(crate) layout: Layout,
    pub(crate) form: NewForm,
    pub(crate) typed: AccountTyped,
    pub(crate) problems: AccountProblems,
    /// The place the form was opened inside, from Add sub-account on Savings' page (the pause's
    /// P10): the way back leads to its page, and the form's action keeps `inside` in its query,
    /// so that a returned form keeps its trail.
    pub(crate) from: Option<TrailStep>,
}

impl AccountNewPage {
    /// The form under `layout`. Opened inside a place, `path` is that place's whole path from
    /// the top-level account down to the place itself, and the trail is Accounts, each step of
    /// it a link, then New account (or New category); otherwise Accounts, New account (the
    /// pause's P10).
    pub(crate) fn new(
        layout: Layout,
        form: NewForm,
        typed: AccountTyped,
        problems: AccountProblems,
        path: Vec<TrailStep>,
    ) -> Self {
        let last = format!("New {}", form.word);
        let mut trail = vec![crumb("Accounts", Some(String::from("/accounts")))];
        for step in &path {
            trail.push(crumb(&step.name, Some(format!("/accounts/{}", step.id))));
        }
        trail.push(crumb(&last, None));
        Self {
            layout: place_layout(layout, trail),
            form,
            typed,
            problems,
            from: path.last().cloned(),
        }
    }
}

/// One account's page (decision 133, worded as milestone 3 slice 0 words it): its name, the
/// place line under it, its owner and balance under Assets and Liabilities, its sub-accounts
/// (sub-categories) with the Other line of its own amount, and its actions: Opening balance,
/// Change account (Change category), Add sub-account (Add sub-category) and Archive; an archived
/// account's are Unarchive, the main one, and Change name (the pause's P4), a built-in one's
/// Change name. A save or a removal of the opening balance that found the account archived
/// meanwhile stands at the top as the layout's message.
#[derive(Template)]
#[template(path = "account.html")]
pub(crate) struct AccountPage {
    pub(crate) layout: Layout,
    pub(crate) view: AccountView,
}

impl AccountPage {
    /// The page under `layout`, with the trail from Accounts through the accounts that hold
    /// it to its name.
    pub(crate) fn new(layout: Layout, view: AccountView) -> Self {
        let trail = account_trail(&view.trail, view.id, &view.name, None);
        Self {
            layout: place_layout(layout, trail),
            view,
        }
    }

    /// The sentence that says what Nage uses a built-in account for (decision 133).
    pub(crate) fn about(&self) -> Option<&'static str> {
        self.view.built_in.map(built_in_about)
    }

    /// The fact Opening balance's figure, as SPEC 6.10 writes it with the book's digits (a
    /// minus before an amount below zero), and its day as a page writes a day (decision 280),
    /// today being the day of the page's balances; `None` when there is none yet or the page
    /// shows no such fact (decision 141).
    pub(crate) fn opening_entered(&self) -> Option<(String, String)> {
        match self.view.opening_balance {
            Some(OpeningFact::Entered { date, amount }) => Some((
                amount.display(self.view.minor_digits).to_string(),
                date.on_a_page(self.view.as_of),
            )),
            Some(OpeningFact::NoneYet) | None => None,
        }
    }

    /// Whether Opening balance is the page's yellow button, first among its actions: an account
    /// that can have one and has none yet (decision 141).
    pub(crate) fn enters_opening_balance(&self) -> bool {
        self.view.opening_balance == Some(OpeningFact::NoneYet)
    }

    /// Whether Opening balance stands, outlined, first among the actions: an account that has
    /// one (decision 141).
    pub(crate) fn changes_opening_balance(&self) -> bool {
        matches!(self.view.opening_balance, Some(OpeningFact::Entered { .. }))
    }

    /// The heading of the list of what is inside it: Sub-accounts, or Sub-categories on a
    /// category's page.
    pub(crate) fn inside_heading(&self) -> &'static str {
        match self.view.word {
            Word::Account => "Sub-accounts",
            Word::Category => "Sub-categories",
        }
    }

    /// The action that opens the create form inside it: Add sub-account, or Add sub-category.
    pub(crate) fn add_inside(&self) -> &'static str {
        match self.view.word {
            Word::Account => "Add sub-account",
            Word::Category => "Add sub-category",
        }
    }
}

/// What Nage uses a built-in account for, as its page says it (decision 133).
pub(crate) fn built_in_about(key: SystemKey) -> &'static str {
    match key {
        SystemKey::OpeningBalances => {
            "Nage uses this account itself: every opening balance is entered against it. It always stays here and cannot be archived. You may rename it."
        }
        SystemKey::ValuationChanges => {
            "Nage uses this account itself: when you update the balance of an account you track by its balance alone, such as a pension, the difference is entered against it. It always stays here and cannot be archived. You may rename it."
        }
        SystemKey::Uncategorized => {
            "Nage uses this category itself: an entry whose category has not been chosen yet waits here. It always stays here and cannot be archived. You may rename it."
        }
        SystemKey::Assets
        | SystemKey::Liabilities
        | SystemKey::Equity
        | SystemKey::Income
        | SystemKey::Expenses => "This is one of Nage's five sections, which stay as they are.",
    }
}

/// The change form (decision 134): Name, Inside and Owner, or the name alone for a built-in or
/// an archived account (the pause's P4). Its hidden fields send back what the form showed: a
/// fresh form's what is saved; a returned form's (422) the shown values the request sent,
/// parsed, never refreshed from what is saved (the pause's P2).
#[derive(Template)]
#[template(path = "account_edit.html")]
pub(crate) struct AccountEditPage {
    pub(crate) layout: Layout,
    pub(crate) form: EditForm,
    pub(crate) typed: AccountTyped,
    pub(crate) problems: AccountProblems,
    pub(crate) shown: SentBoxes,
}

impl AccountEditPage {
    /// The form under `layout`, with the trail from Accounts through the account to Change,
    /// sending back `shown` as what it showed.
    pub(crate) fn new(
        layout: Layout,
        form: EditForm,
        typed: AccountTyped,
        problems: AccountProblems,
        shown: SentBoxes,
    ) -> Self {
        let trail = account_trail(&form.trail, form.id, &form.name, Some("Change"));
        Self {
            layout: place_layout(layout, trail),
            form,
            typed,
            problems,
            shown,
        }
    }

    /// The hint under Inside.
    pub(crate) fn inside_help(&self) -> Option<String> {
        Some(inside_help(self.form.kind))
    }

    /// The heading: Change name for a built-in or an archived account, else Change account or
    /// Change category.
    pub(crate) fn heading(&self) -> String {
        change_heading(&self.form)
    }

    /// The hidden field `shown_name`, `shown_inside` or `shown_owner`, by `field`.
    pub(crate) fn shown(&self, field: &str) -> Option<String> {
        shown_field(&self.shown, field)
    }
}

/// The heading of a change form (decision 134, the pause's P4).
pub(crate) fn change_heading(form: &EditForm) -> String {
    if form.built_in.is_some() || form.archived {
        String::from("Change name")
    } else {
        format!("Change {}", form.word)
    }
}

/// What a fresh change form sends back as what it showed: what is saved now.
pub(crate) fn shown_from_saved(saved: &AccountBoxes) -> SentBoxes {
    SentBoxes {
        name: Sent::Value(saved.name.clone()),
        inside: saved.parent.map_or(Sent::Absent, Sent::Value),
        owner: Sent::Value(saved.owner),
    }
}

/// The value of the hidden field `field` (`shown_name`, `shown_inside` or `shown_owner`) for
/// `shown`, or `None` to leave the field out: a box whose shown value was absent or malformed
/// is sent as absent again, so that it still equals nothing saved (the pause's P2). Joint is
/// the empty text; a number is written as Nage prints it.
pub(crate) fn shown_field(shown: &SentBoxes, field: &str) -> Option<String> {
    match field {
        "shown_name" => match &shown.name {
            Sent::Value(name) => Some(name.clone()),
            Sent::Absent | Sent::Malformed => None,
        },
        "shown_inside" => match shown.inside {
            Sent::Value(id) => Some(id.to_string()),
            Sent::Absent | Sent::Malformed => None,
        },
        "shown_owner" => match shown.owner {
            Sent::Value(Some(id)) => Some(id.to_string()),
            Sent::Value(None) => Some(String::new()),
            Sent::Absent | Sent::Malformed => None,
        },
        _ => None,
    }
}

/// The one hint under a change form's Inside box (decision 134, worded as milestone 3 slice 0
/// words it): the form's own section, and how to have the thing under the other section it could
/// be mistaken for; under Equity, which has no other section to go to, the first sentence alone.
pub(crate) fn inside_help(kind: Kind) -> String {
    let section = kind.root_name();
    let other = match kind {
        Kind::Asset => Some(Kind::Liability),
        Kind::Liability => Some(Kind::Asset),
        Kind::Income => Some(Kind::Expense),
        Kind::Expense => Some(Kind::Income),
        Kind::Equity => None,
    };
    match other {
        Some(other) => format!(
            "It stays under {section}. To have it under {}, make a new one there and archive this one.",
            other.root_name()
        ),
        None => format!("It stays under {section}."),
    }
}

/// The page of a change that clashed with another save (decision 134, 409; the pause's P2):
/// the refused box at the top, what is saved now in the clashing boxes only, the form with
/// what the person typed in the boxes they changed and what is saved now in every other box,
/// and hidden values that are what is saved now, so that Save mine writes only the person's
/// own boxes; Save mine and Cancel, which leads to the account's page (milestone 3 slice 0's
/// D6).
#[derive(Template)]
#[template(path = "account_clash.html")]
pub(crate) struct AccountClashPage {
    pub(crate) layout: Layout,
    pub(crate) form: EditForm,
    pub(crate) typed: AccountTyped,
    /// No problem shows on this page; the shared boxes read it.
    pub(crate) problems: AccountProblems,
    /// What is saved now in each clashing box: its label and its value in words.
    pub(crate) saved: Vec<(&'static str, String)>,
    /// What is saved now, sent back as what the form showed.
    pub(crate) shown: SentBoxes,
}

impl AccountClashPage {
    /// The page under `layout` for `clash`, `typed` the form as the person sent it, with the
    /// trail from Accounts through the account to Change.
    pub(crate) fn new(layout: Layout, form: EditForm, clash: Clash, typed: AccountTyped) -> Self {
        let trail = account_trail(&form.trail, form.id, &form.name, Some("Change"));
        let saved = saved_lines(&form, &clash);
        let typed = clash_boxes(&clash, typed);
        let shown = shown_from_saved(&clash.saved);
        Self {
            layout: place_layout(layout, trail),
            form,
            typed,
            problems: AccountProblems::default(),
            saved,
            shown,
        }
    }

    /// No hint under Inside: the form showed it already, and the opening balance's page of this
    /// kind shows none either (words.md section 6).
    pub(crate) fn inside_help(&self) -> Option<String> {
        None
    }

    /// The heading, as the change form's; Change account when the form of an archived account
    /// keeps its Inside and Owner boxes (`nage_core::chart::clash_form`).
    pub(crate) fn heading(&self) -> String {
        if self.form.archived && self.form.places.is_some() {
            format!("Change {}", self.form.word)
        } else {
            change_heading(&self.form)
        }
    }

    /// The hidden field `shown_name`, `shown_inside` or `shown_owner`, by `field`.
    pub(crate) fn shown(&self, field: &str) -> Option<String> {
        shown_field(&self.shown, field)
    }
}

/// The boxes of the clash page (the pause's P2): what the person typed in each box of
/// `clash.changed`, and what is saved now (`clash.saved`) in every other box.
pub(crate) fn clash_boxes(clash: &Clash, typed: AccountTyped) -> AccountTyped {
    let changed = |name: BoxName| clash.changed.contains(&name);
    let saved = &clash.saved;
    AccountTyped {
        name: if changed(BoxName::Name) {
            typed.name
        } else {
            saved.name.clone()
        },
        inside: if changed(BoxName::Inside) {
            typed.inside
        } else {
            saved
                .parent
                .map(|parent| parent.to_string())
                .unwrap_or_default()
        },
        owner: if changed(BoxName::Owner) {
            typed.owner
        } else {
            saved
                .owner
                .map(|owner| owner.to_string())
                .unwrap_or_default()
        },
    }
}

/// The page of Archive or Unarchive (decision 135, as milestone 3 slice 0 makes it look first):
/// the heading, the place line, and either what will happen with its two buttons (Archive or
/// Unarchive, and Cancel) or, when the operation would be refused now, Not yet. with the
/// refusal's line and the one outlined button Back. A refused POST shows the same page with the
/// same words (422).
#[derive(Template)]
#[template(path = "account_confirm.html")]
pub(crate) struct AccountConfirmPage {
    pub(crate) layout: Layout,
    pub(crate) view: AccountView,
    /// Archive when true, Unarchive when false.
    pub(crate) archive: bool,
    /// The line of what the operation would refuse now (`nage_core::accounts::AccountError::line`
    /// of the core's look, `archive_refusal` or `unarchive_refusal`, or of the operation's own
    /// refusal on a POST), which the page writes after Not yet.; `None` when it can be done.
    pub(crate) not_yet: Option<String>,
}

impl AccountConfirmPage {
    /// The page under `layout`, with the trail from Accounts through the account to Archive
    /// or Unarchive, saying `not_yet` in place of what will happen when it is given.
    pub(crate) fn new(
        layout: Layout,
        view: AccountView,
        archive: bool,
        not_yet: Option<String>,
    ) -> Self {
        let last = if archive { "Archive" } else { "Unarchive" };
        let trail = account_trail(&view.trail, view.id, &view.name, Some(last));
        Self {
            layout: place_layout(layout, trail),
            view,
            archive,
            not_yet,
        }
    }

    /// What will happen: on the archive page an account's sentence, or a category's with the
    /// one about reports (D5); on the unarchive page its own.
    pub(crate) fn what_happens(&self) -> &'static str {
        match (self.archive, self.view.word) {
            (true, Word::Account) => {
                "It leaves the lists and takes no new entries. Nothing is deleted; you can bring it back."
            }
            (true, Word::Category) => {
                "It leaves the lists and takes no new entries. Its entries stay in every report. Nothing is deleted; you can bring it back."
            }
            (false, _) => "It returns to the lists and takes new entries again.",
        }
    }
}

/// What the clash page's block "Saved now" shows (decision 134): for each clashing box, its
/// label (Name, Inside, Owner) and what is saved in it now, in words: the name; the place that
/// holds it as a line of the pick list writes it, the section's own name for directly under it
/// (`EditForm::parent_line`); the owner as the Owner box writes the person, or Joint.
pub(crate) fn saved_lines(form: &EditForm, clash: &Clash) -> Vec<(&'static str, String)> {
    let saved = &clash.saved;
    clash
        .boxes
        .iter()
        .map(|name| match name {
            BoxName::Name => ("Name", saved.name.clone()),
            BoxName::Inside => ("Inside", form.parent_line.clone()),
            BoxName::Owner => ("Owner", saved_owner(form, saved.owner)),
        })
        .collect()
}

/// Who owns the account now, in words: Joint, or the person as the form's list writes them, the
/// username in brackets where two people share a display name (decision 290).
fn saved_owner(form: &EditForm, owner: Option<UserId>) -> String {
    match owner {
        None => String::from("Joint"),
        Some(id) => form
            .owners
            .iter()
            .flatten()
            .find(|choice| choice.id == id)
            .map(|choice| choice.display_name.clone())
            .unwrap_or_default(),
    }
}

/// The account an opening-balance page is about (decision 141): what its pages name, taken from
/// the core's read for these pages (`nage_core::chart::opening_balance_account`, the pause's P5),
/// never from the roll-up of balances (A7); the web rebuilds no rule of the core from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OpeningAccount {
    pub(crate) id: AccountId,
    pub(crate) name: String,
    /// The place line under the heading, with the section in front, such as
    /// `Assets › Checking` (`nage_core::chart::OpeningBalanceAccount::place_line`).
    pub(crate) place_line: String,
    /// Assets or Liabilities: it words the amount box and the tick box.
    pub(crate) kind: Kind,
    /// The accounts that hold it, the top-level one first.
    pub(crate) trail: Vec<TrailStep>,
    pub(crate) minor_digits: MinorDigits,
}

/// What the opening-balance form shows in its boxes (decision 141): what was typed, kept on a
/// refused form and on a clash page, or what is saved, an amount below zero without its minus
/// and with the tick box ticked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OpeningTyped {
    pub(crate) date: String,
    pub(crate) amount: String,
    pub(crate) below_zero: bool,
}

/// The problems of a refused opening-balance form, each under its box, both at once (decision
/// 145): the line alone of the core's `OpeningBoxRefusal` (`OpeningBoxRefusal::line`), what was
/// not done standing at the top.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OpeningProblems {
    pub(crate) date: Option<String>,
    pub(crate) amount: Option<String>,
}

/// The label of the amount box (decision 141): Balance under Assets, Amount owed under
/// Liabilities.
pub(crate) fn amount_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Liability => "Amount owed",
        _ => "Balance",
    }
}

/// The words of the tick box under the amount box (decision 141, the pause's P6, worded as
/// milestone 3 slice 0 words it), which makes the amount one below zero.
pub(crate) fn tick_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Liability => "It was in credit",
        _ => "It was overdrawn",
    }
}

/// The one hint of the opening-balance form, under Day (milestone 3 slice 0): a fixed text.
pub(crate) const DAY_HINT: &str =
    "The day before your first file starts. For a file from 1 Oct: 30 Sep.";

/// The trail's last step on the form and its clash pages (decision 140).
pub(crate) const OPENING_BALANCE_STEP: &str = "Opening balance";

/// The trail's last step on the Remove confirmation (decision 143).
pub(crate) const REMOVE_OPENING_BALANCE_STEP: &str = "Remove opening balance";

/// The opening-balance form at `/accounts/<number>/opening-balance` (decisions 140 and 141, as
/// milestone 3 slice 0 words it): the trail, the heading Opening balance whether one exists or
/// not, the place line, Day with its one hint, the amount box labelled by section (Balance,
/// Amount owed) and the tick under it, the yellow Save, Cancel and, where an opening balance
/// exists, Remove, outlined and apart. A refused form (422) keeps what was typed, the tick as
/// sent, the line of every refused box under it, and what was not done with the count at the
/// top.
#[derive(Template)]
#[template(path = "opening_balance.html")]
pub(crate) struct OpeningBalancePage {
    pub(crate) layout: Layout,
    pub(crate) account: OpeningAccount,
    /// The entry the change form names and the version it shows, sent back in hidden fields;
    /// `None` on the form that enters one.
    pub(crate) entry: Option<(TransactionId, i64)>,
    pub(crate) typed: OpeningTyped,
    pub(crate) problems: OpeningProblems,
    /// Today, the server's day in the configured zone (A8): the day box's latest day.
    pub(crate) today: Date,
}

impl OpeningBalancePage {
    /// The form under `layout`, with the trail from Accounts through the account to Opening
    /// balance.
    pub(crate) fn new(
        layout: Layout,
        account: OpeningAccount,
        entry: Option<(TransactionId, i64)>,
        typed: OpeningTyped,
        problems: OpeningProblems,
        today: Date,
    ) -> Self {
        let trail = account_trail(
            &account.trail,
            account.id,
            &account.name,
            Some(OPENING_BALANCE_STEP),
        );
        Self {
            layout: place_layout(layout, trail),
            account,
            entry,
            typed,
            problems,
            today,
        }
    }

    /// The form's one hint, under Day.
    pub(crate) fn day_hint(&self) -> Option<&'static str> {
        Some(DAY_HINT)
    }

    /// The amount box's label.
    pub(crate) fn amount_label(&self) -> &'static str {
        amount_label(self.account.kind)
    }

    /// The tick box's words.
    pub(crate) fn tick_label(&self) -> &'static str {
        tick_label(self.account.kind)
    }
}

/// The page of a save that met another save or removal (decision 144, 409, as milestone 3 slice
/// 0 words it): headed Opening balance on all three, the sentence at the top, a block Saved now
/// (Day and the amount saved now, or No opening balance), a block Your change with both boxes
/// and the tick as sent, without the hint, and the same pair of buttons on all three, Save mine
/// and Cancel, which leads to the account's page (D6). Nothing is merged.
#[derive(Template)]
#[template(path = "opening_balance_clash.html")]
pub(crate) struct OpeningBalanceClashPage {
    pub(crate) layout: Layout,
    pub(crate) account: OpeningAccount,
    pub(crate) clash: OpeningClash,
    pub(crate) typed: OpeningTyped,
    /// No problem shows on this page; the shared boxes read it.
    pub(crate) problems: OpeningProblems,
    /// Today, the server's day in the configured zone: the day box's latest day, and the year
    /// the day under Saved now is written without (decision 280).
    pub(crate) today: Date,
}

impl OpeningBalanceClashPage {
    /// The page under `layout` for `clash`, `typed` the boxes as the person sent them, with
    /// the trail from Accounts through the account to Opening balance; the clash's sentence is
    /// the layout's message.
    pub(crate) fn new(
        layout: Layout,
        account: OpeningAccount,
        clash: OpeningClash,
        typed: OpeningTyped,
        today: Date,
    ) -> Self {
        let trail = account_trail(
            &account.trail,
            account.id,
            &account.name,
            Some(OPENING_BALANCE_STEP),
        );
        Self {
            layout: place_layout(layout, trail),
            account,
            clash,
            typed,
            problems: OpeningProblems::default(),
            today,
        }
    }

    /// The entry and the version Save mine names, which are the ones saved now; `None` after a
    /// removal, whose Save mine enters a new one.
    pub(crate) fn entry(&self) -> Option<(TransactionId, i64)> {
        self.clash.saved().map(|saved| (saved.id, saved.version))
    }

    /// No hint shows on this page.
    pub(crate) fn day_hint(&self) -> Option<&'static str> {
        None
    }

    /// The amount box's label.
    pub(crate) fn amount_label(&self) -> &'static str {
        amount_label(self.account.kind)
    }

    /// The tick box's words.
    pub(crate) fn tick_label(&self) -> &'static str {
        tick_label(self.account.kind)
    }
}

/// The confirmation of Remove at `/accounts/<number>/opening-balance/remove` (decision 143, as
/// milestone 3 slice 0 words it): the trail, Remove the opening balance?, the place line, the
/// line You typed 0. when a zero saved on the form led here, the figure and its day on a line of
/// their own, the sentence that it cannot be brought back, the yellow Remove, which names the
/// entry and the version shown, and Cancel. After a removal that met a change, the same page
/// with the figure as it is now and the sentence at the top (409).
#[derive(Template)]
#[template(path = "opening_balance_remove.html")]
pub(crate) struct OpeningBalanceRemovePage {
    pub(crate) layout: Layout,
    pub(crate) account: OpeningAccount,
    /// The entry as saved now, which the page shows and Remove names.
    pub(crate) saved: OpeningBalance,
    /// Whether the page answers a zero typed on the form (decision 143).
    pub(crate) typed_zero: bool,
    /// Today, the server's day in the configured zone: the year the entry's day is written
    /// without (decision 280).
    pub(crate) today: Date,
}

impl OpeningBalanceRemovePage {
    /// The page under `layout`, with the trail from Accounts through the account to Remove
    /// opening balance.
    pub(crate) fn new(
        layout: Layout,
        account: OpeningAccount,
        saved: OpeningBalance,
        typed_zero: bool,
        today: Date,
    ) -> Self {
        let trail = account_trail(
            &account.trail,
            account.id,
            &account.name,
            Some(REMOVE_OPENING_BALANCE_STEP),
        );
        Self {
            layout: place_layout(layout, trail),
            account,
            saved,
            typed_zero,
            today,
        }
    }
}

/// The heading of the Origin check's 403 page, which the refusal of an appearance Nage does
/// not offer shares.
pub(crate) const CROSS_SITE_HEADING: &str = "Form not accepted";

/// The heading of the body limit's 413 page.
pub(crate) const TOO_LARGE_HEADING: &str = "Form too large";

/// Renders `page` as [`render`] does and answers it with `status`; a failed render keeps its
/// 500.
pub(crate) fn render_with<T: Template>(status: StatusCode, page: &T) -> Response {
    let rendered = render(page);
    if rendered.status() != StatusCode::OK {
        return rendered;
    }
    (status, rendered).into_response()
}

/// Renders `page` to a `String` and answers it as HTML; a failed render is logged and
/// answers 500 (decision 50).
pub(crate) fn render<T: Template>(page: &T) -> Response {
    match page.render() {
        Ok(html) => Html(html).into_response(),
        Err(error) => {
            tracing::error!(%error, "cannot render a page");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
