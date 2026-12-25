//! Users (SPEC 5.1, 5.3, INV-26's Core half, decisions 92, 93, 96, 106, 112 and 114): the first
//! admin, created at setup with no creator, and every later user, created by an existing,
//! enabled admin; usernames unique by the fold of decision 95 and found by it at sign-in; one's
//! own password change and an admin's reset, each of which writes who changed the user and
//! when and ends the sessions decision 112 names. Passwords are hashed by the caller
//! (`crate::password`), outside the transaction; the core stores the hash as opaque text and
//! hands it back only through [`user_by_username`], for the caller to verify against.

use std::collections::BTreeMap;
use std::fmt;

use crate::fold::NameError;
use crate::sessions::SessionId;
use crate::storage::WriteTransaction;
use crate::timestamp::Timestamp;

/// A user's id: `users.id`, a plain integer primary key that is never reused, since users are
/// never deleted (SPEC 5.1 deactivates them).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, sqlx::Type)]
#[sqlx(transparent)]
pub struct UserId(pub i64);

impl fmt::Display for UserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A row of `users` as the core reads it (the password hash stays in the database).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    pub id: UserId,
    pub username: String,
    pub display_name: String,
    pub is_admin: bool,
    /// `None` for the first admin only (decision 92).
    pub created_by: Option<UserId>,
    pub created_at: Timestamp,
    /// Set together with `updated_at` at the first edit: a password change or reset
    /// (decision 112), and milestone 15's edits.
    pub updated_by: Option<UserId>,
    pub updated_at: Option<Timestamp>,
    /// Set together with `disabled_at` by a deactivation, cleared by a reactivation.
    pub disabled_by: Option<UserId>,
    pub disabled_at: Option<Timestamp>,
}

impl User {
    /// Whether the user is active: not deactivated (SPEC 5.1).
    pub fn is_enabled(&self) -> bool {
        self.disabled_at.is_none()
    }
}

/// The initial of `display_name`, which a phone's shell shows for the person (decision 277): the
/// first letter or digit, written as it is, with the combining marks (the accents) typed directly
/// after it. Signs, spaces and emoji before it are passed over; `None` for a name that holds no
/// letter and no digit.
///
/// An emoji that Unicode counts as a letter or a digit is passed over like any other, with the
/// marks typed after it: one that lies in U+1F000 to U+1FAFF, the blocks of pictures, where no
/// script keeps a letter or a digit (the red A button), and one with the emoji selector U+FE0F or
/// the key cap sign U+20E3 right after it (the key cap one).
pub fn initial(display_name: &str) -> Option<String> {
    let mut rest = display_name.chars().peekable();
    while let Some(first) = rest.find(|character| character.is_alphanumeric()) {
        let is_emoji = ('\u{1F000}'..='\u{1FAFF}').contains(&first)
            || matches!(rest.peek(), Some('\u{FE0F}' | '\u{20E3}'));
        let mut initial = String::from(first);
        while let Some(mark) =
            rest.next_if(|mark| unicode_normalization::char::is_combining_mark(*mark))
        {
            initial.push(mark);
        }
        if !is_emoji {
            return Some(initial);
        }
    }
    None
}

/// What people are ordered by wherever pages list them (decisions 119 and 132): the fold of the
/// display name, then of the username, then the number.
pub(crate) fn name_order(user: &User) -> (String, String, UserId) {
    (
        fold::fold(&user.display_name),
        fold::fold(&user.username),
        user.id,
    )
}

/// The place of each owner among accounts of one name (SPEC decision 288): joint first, then the
/// people in the order of [`name_order`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OwnerOrder(BTreeMap<UserId, usize>);

impl OwnerOrder {
    /// The order of `users`, every user of the book.
    pub(crate) fn of(users: &[User]) -> Self {
        let mut ordered: Vec<&User> = users.iter().collect();
        ordered.sort_by_cached_key(|user| name_order(user));
        Self(
            ordered
                .into_iter()
                .enumerate()
                .map(|(place, user)| (user.id, place.saturating_add(1)))
                .collect(),
        )
    }

    /// The place of `owner`: 0 for no owner, then 1, 2, 3 for the people; an owner whose row is
    /// missing, which only a damaged book holds, stands last.
    pub(crate) fn place(&self, owner: Option<UserId>) -> usize {
        owner.map_or(0, |id| self.0.get(&id).copied().unwrap_or(usize::MAX))
    }
}

/// What a new user is made of (W1, W14): the username and display name as typed, which
/// [`create_user`] normalizes, the password hash the caller computed, and whether the user is
/// an admin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewUser {
    pub username: String,
    pub display_name: String,
    pub password_hash: String,
    pub is_admin: bool,
}

/// Creates a user at `now` (SPEC 5.1, decision 96). `by` is `None` only for the first admin,
/// while the users table is empty (then `new.is_admin` must be true: `FirstUserMustBeAdmin`);
/// every later user names its creator, an existing, enabled admin (`CreatorRequired`,
/// `NoSuchCreator`, `CreatorNotAdmin`). The username and display name are normalized and
/// checked (`fold::checked_name`, a colon refused), the password hash must not be empty, and
/// the username must be new by the fold (`UsernameTaken`). The row's `updated_*` and
/// `disabled_*` pairs start empty (decision 92). Returns the row as stored.
pub async fn create_user(
    tx: &mut WriteTransaction,
    by: Option<UserId>,
    now: Timestamp,
    new: &NewUser,
) -> Result<User, UserError> {
    let username = fold::checked_name(&new.username).map_err(UserError::Username)?;
    let display_name = fold::checked_name(&new.display_name).map_err(UserError::DisplayName)?;
    if new.password_hash.is_empty() {
        return Err(UserError::PasswordHashEmpty);
    }
    let existing = count_users(tx).await?;
    match by {
        None if existing > 0 => return Err(UserError::CreatorRequired),
        None if !new.is_admin => return Err(UserError::FirstUserMustBeAdmin),
        None => {}
        Some(creator) => match user(tx, creator).await? {
            None => return Err(UserError::NoSuchCreator),
            Some(creator) if !creator.is_admin || !creator.is_enabled() => {
                return Err(UserError::CreatorNotAdmin {
                    username: creator.username,
                });
            }
            Some(_) => {}
        },
    }
    let folded = fold::fold(&username);
    let taken = sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "count!: i64" FROM users WHERE username_folded = ?1"#,
        folded
    )
    .fetch_one(&mut **tx)
    .await?;
    if taken > 0 {
        return Err(UserError::UsernameTaken);
    }
    let id = sqlx::query!(
        "INSERT INTO users (username, username_folded, display_name, password_hash, is_admin, created_by, created_at, updated_by, updated_at, disabled_by, disabled_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, NULL, NULL, NULL)",
        username,
        folded,
        display_name,
        new.password_hash,
        new.is_admin,
        by,
        now
    )
    .execute(&mut **tx)
    .await?
    .last_insert_rowid();
    user(tx, UserId(id))
        .await?
        .ok_or(UserError::Database(sqlx::Error::RowNotFound))
}

/// A user with the stored password hash, as a sign-in and the commands read it by username
/// (decision 106). Its `Debug` form never shows the hash.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub user: User,
    /// `users.password_hash` as stored: a PHC string `password::verify` reads.
    pub password_hash: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("user", &self.user)
            .field("password_hash", &"<hidden>")
            .finish()
    }
}

/// The user whose username has the fold of `typed` (decisions 95 and 106), with the stored
/// hash, or `None`: a sign-in and the commands' `--by` and `--username` find a user by what was
/// typed, in any case and any spelling the fold makes equal. A deactivated user is found like
/// any other (`user.is_enabled()` says so). A text that is no user's username, an empty one
/// included, finds nobody and is never an error.
pub async fn user_by_username(
    conn: &mut sqlx::SqliteConnection,
    typed: &str,
) -> Result<Option<Credentials>, sqlx::Error> {
    let folded = fold::fold(typed);
    let row = sqlx::query_as!(
        CredentialsRow,
        r#"SELECT id AS "id!: UserId", username, display_name, is_admin AS "is_admin!: bool", created_by AS "created_by?: UserId", created_at AS "created_at!: Timestamp", updated_by AS "updated_by?: UserId", updated_at AS "updated_at?: Timestamp", disabled_by AS "disabled_by?: UserId", disabled_at AS "disabled_at?: Timestamp", password_hash FROM users WHERE username_folded = ?1"#,
        folded
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(Credentials::from))
}

/// One's own password change at `now` (SPEC 5.3, decisions 93 and 112), after the caller
/// verified the current password against `verified.password_hash` and hashed the new one, both
/// outside the transaction. Reads the user again and refuses unless the user still exists
/// (`NoSuchUser`), is still active (`Deactivated`) and still holds the hash that was verified
/// (`ChangedMeanwhile`: a reset or another change committed in between wins, as it does at a
/// sign-in); an empty new hash is refused too (`PasswordHashEmpty`). Then stores
/// `password_hash`, writes `updated_by` (the user) and `updated_at`, and ends every other session
/// of the user while keeping `keep`, the session in use. A refusal writes nothing. Returns the
/// row as stored.
pub async fn change_own_password(
    tx: &mut WriteTransaction,
    verified: &Credentials,
    now: Timestamp,
    password_hash: &str,
    keep: SessionId,
) -> Result<User, PasswordChangeError> {
    let id = verified.user.id;
    let Some(current) = credentials(tx, id).await? else {
        return Err(PasswordChangeError::NoSuchUser { user: id });
    };
    if !current.user.is_enabled() {
        return Err(PasswordChangeError::Deactivated {
            username: current.user.username,
        });
    }
    if current.password_hash != verified.password_hash {
        return Err(PasswordChangeError::ChangedMeanwhile {
            username: current.user.username,
        });
    }
    if password_hash.is_empty() {
        return Err(PasswordChangeError::PasswordHashEmpty);
    }
    store_password(tx, id, password_hash, id, now).await?;
    sessions::end_other_sessions(tx, id, keep).await?;
    reload(tx, id).await
}

/// An admin's reset of `user`'s password at `now` (SPEC 5.3, decisions 93, 96 and 112), after
/// the caller hashed the new one outside the transaction: stores `password_hash`, writes
/// `updated_by` (the admin) and `updated_at`, and ends every session of the user. `by` must be
/// an existing (`NoSuchAdmin`), enabled admin (`NotAnAdmin`) and may be the user being reset,
/// so that an admin who forgot their password recovers at the server's terminal; `user` must
/// exist (`NoSuchUser`); the hash must not be empty (`PasswordHashEmpty`); a refusal writes
/// nothing. Nothing forces a change at the next sign-in. Returns the row as stored.
pub async fn reset_password(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    user: UserId,
    password_hash: &str,
) -> Result<User, PasswordChangeError> {
    let Some(admin) = self::user(tx, by).await? else {
        return Err(PasswordChangeError::NoSuchAdmin { admin: by });
    };
    if !admin.is_admin || !admin.is_enabled() {
        return Err(PasswordChangeError::NotAnAdmin {
            username: admin.username,
        });
    }
    if self::user(tx, user).await?.is_none() {
        return Err(PasswordChangeError::NoSuchUser { user });
    }
    if password_hash.is_empty() {
        return Err(PasswordChangeError::PasswordHashEmpty);
    }
    store_password(tx, user, password_hash, by, now).await?;
    sessions::end_user_sessions(tx, user).await?;
    reload(tx, user).await
}

/// How many users exist.
pub async fn count_users(conn: &mut sqlx::SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(r#"SELECT COUNT(*) AS "count!: i64" FROM users"#)
        .fetch_one(conn)
        .await
}

/// The user `id`, or `None`.
pub async fn user(
    conn: &mut sqlx::SqliteConnection,
    id: UserId,
) -> Result<Option<User>, sqlx::Error> {
    sqlx::query_as!(
        User,
        r#"SELECT id AS "id!: UserId", username, display_name, is_admin AS "is_admin!: bool", created_by AS "created_by?: UserId", created_at AS "created_at!: Timestamp", updated_by AS "updated_by?: UserId", updated_at AS "updated_at?: Timestamp", disabled_by AS "disabled_by?: UserId", disabled_at AS "disabled_at?: Timestamp" FROM users WHERE id = ?1"#,
        id
    )
    .fetch_optional(conn)
    .await
}

/// Every user, active and deactivated, in the order they were created (by id: users are never
/// deleted and ids never reused): what the account pages' owner lists and colours read
/// (decisions 132 and 138).
pub async fn users(conn: &mut sqlx::SqliteConnection) -> Result<Vec<User>, sqlx::Error> {
    sqlx::query_as!(
        User,
        r#"SELECT id AS "id!: UserId", username, display_name, is_admin AS "is_admin!: bool", created_by AS "created_by?: UserId", created_at AS "created_at!: Timestamp", updated_by AS "updated_by?: UserId", updated_at AS "updated_at?: Timestamp", disabled_by AS "disabled_by?: UserId", disabled_at AS "disabled_at?: Timestamp" FROM users ORDER BY id"#
    )
    .fetch_all(conn)
    .await
}

/// Why a user could not be created (decisions 96 and 114). Each refusal has two parts
/// ([`UserError::two_parts`], decision 279): Not created. and the line, which stands under its box
/// where a form shows it ([`UserError::line`]); a username or a display name refused by the name
/// rule is the line alone ([`NameError::line`], milestone 3 slice 0), the same line every name box
/// shows. A command says each in its own words ([`UserError::at_the_terminal`]); a database
/// failure is not a refusal and passes its message on.
#[derive(Debug)]
pub enum UserError {
    /// The username is refused by the name rules.
    Username(NameError),
    /// The display name is refused by the name rules.
    DisplayName(NameError),
    /// The password hash is empty.
    PasswordHashEmpty,
    /// The first user of the book must be an admin.
    FirstUserMustBeAdmin,
    /// A user exists, so the new one must name its creator.
    CreatorRequired,
    /// The creator does not exist.
    NoSuchCreator,
    /// The creator is not an admin, or is deactivated: `username` is the creator's, as stored.
    CreatorNotAdmin { username: String },
    /// Another user has this username, ignoring case.
    UsernameTaken,
    /// Any database failure.
    Database(sqlx::Error),
}

impl fmt::Display for UserError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            refusal => match refusal.two_parts() {
                Some(parts) => write!(f, "{parts}"),
                None => Ok(()),
            },
        }
    }
}

impl UserError {
    /// The refusal in two parts (decision 279): Not created. and the line; a username or a display
    /// name refused by the name rule has the line alone, since the form gives what was not done.
    /// `None` for a database failure, which is not a refusal.
    pub fn two_parts(&self) -> Option<TwoParts> {
        let not_created = |line: &str| TwoParts::new(NotDone::Created, line);
        Some(match self {
            Self::Username(error) | Self::DisplayName(error) => TwoParts::line_alone(error.line()),
            Self::PasswordHashEmpty => not_created("Type a password."),
            Self::FirstUserMustBeAdmin => not_created("The first user must be an admin."),
            Self::CreatorRequired => not_created("Name the admin who adds this user."),
            Self::NoSuchCreator => {
                not_created("The admin named as adding this user does not exist.")
            }
            Self::CreatorNotAdmin { username } => not_created(&format!(
                "{username} is not an active admin. Only an active admin adds users."
            )),
            Self::UsernameTaken => not_created(
                "Another user has this username. Capitals and extra spaces do not count. Pick another.",
            ),
            Self::Database(_) => return None,
        })
    }

    /// The line: the reason and what to do; `None` for a database failure.
    pub fn line(&self) -> Option<String> {
        self.two_parts().map(|parts| parts.line)
    }

    /// The refusal as a command says it at the terminal (decision 150 as the pause amended it),
    /// beside the page's two parts above: `None` for a database failure, and for the refusals no
    /// command meets, since `nage init` and `nage user add` find the admin and hash the password
    /// before they create a user (`PasswordHashEmpty`, `FirstUserMustBeAdmin`, `CreatorRequired`,
    /// `NoSuchCreator`).
    pub fn at_the_terminal(&self) -> Option<AtTheTerminal> {
        Some(match self {
            Self::Username(error) => name_at_the_terminal("username", "--username", *error),
            Self::DisplayName(error) => {
                name_at_the_terminal("display name", "--display-name", *error)
            }
            Self::CreatorNotAdmin { username } => AtTheTerminal::new(
                format!(
                    "{username}, who was named with --by, is not an active admin, and only an active admin can add users."
                ),
                "Name an active admin with --by, then run the command again.",
            ),
            Self::UsernameTaken => AtTheTerminal::new(
                "Another user already has this username; usernames that differ only in capitals or extra spaces count as the same.",
                "Give a different username with --username, then run the command again.",
            ),
            Self::PasswordHashEmpty
            | Self::FirstUserMustBeAdmin
            | Self::CreatorRequired
            | Self::NoSuchCreator
            | Self::Database(_) => return None,
        })
    }
}

impl std::error::Error for UserError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Username(error) | Self::DisplayName(error) => Some(error),
            Self::Database(error) => Some(error),
            _ => None,
        }
    }
}

impl From<sqlx::Error> for UserError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

/// A name rule's refusal of a `subject` ("username", "display name", "book name") as a command
/// says it at the terminal, naming the `option` that gives it ("--username", "--display-name",
/// "--book-name"): the reason a whole sentence in `NameError`'s own wording, what is wrong with
/// what was typed (decision 136, amending 114), and what now ending "then run the command again"
/// (decision 150 as the pause amended it). The angle and the middle dot are named as themselves
/// (milestone 3 slice 0): The username contains the sign ›.
pub(crate) fn name_at_the_terminal(subject: &str, option: &str, error: NameError) -> AtTheTerminal {
    let now = match error {
        NameError::Empty => format!("Give a {subject} with {option}, then run the command again."),
        NameError::TooLong { .. } => {
            format!("Give a shorter {subject} with {option}, then run the command again.")
        }
        NameError::Control => format!(
            "Give the {subject} with {option} on one line, without a tab or another character that cannot be shown, then run the command again."
        ),
        NameError::Colon => format!(
            "Give the {subject} with {option} without the colon, then run the command again."
        ),
        NameError::Angle | NameError::MiddleDot => format!(
            "Give the {subject} with {option} without that sign, then run the command again."
        ),
    };
    AtTheTerminal::new(format!("The {subject} {error}."), now)
}

/// Why a password was not changed or reset (decision 112). Each refusal has two parts
/// ([`PasswordChangeError::two_parts`], decision 279): Not saved. and the line, which names the
/// user, where it names one, by username where the user is known and by number where it is not; a
/// database failure is not a refusal and passes its message on.
#[derive(Debug)]
pub enum PasswordChangeError {
    /// The user whose password was to change does not exist.
    NoSuchUser { user: UserId },
    /// One's own change: the user is deactivated.
    Deactivated { username: String },
    /// One's own change: the stored hash is no longer the one the current password was verified
    /// against, since the password was changed or reset in between.
    ChangedMeanwhile { username: String },
    /// A reset: the acting admin does not exist.
    NoSuchAdmin { admin: UserId },
    /// A reset: the acting user is not an admin, or is deactivated.
    NotAnAdmin { username: String },
    /// The new password hash is empty.
    PasswordHashEmpty,
    /// Any database failure.
    Database(sqlx::Error),
}

impl fmt::Display for PasswordChangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(error) => write!(f, "database error: {error}"),
            refusal => match refusal.two_parts() {
                Some(parts) => write!(f, "{parts}"),
                None => Ok(()),
            },
        }
    }
}

impl PasswordChangeError {
    /// The refusal in two parts (decision 279): Not saved. and the line. `None` for a database
    /// failure, which is not a refusal. The sign-in page shows the line of `ChangedMeanwhile`
    /// after New password not saved. ([`NotDone::naming`]), since that page is not the form.
    pub fn two_parts(&self) -> Option<TwoParts> {
        let line = match self {
            Self::NoSuchUser { user } => format!("No user has the number {user}."),
            Self::Deactivated { username } => format!("{username} is deactivated. Ask an admin."),
            Self::ChangedMeanwhile { .. } => String::from(
                "Your password was changed or reset elsewhere a moment ago. Sign in with the password from that change.",
            ),
            Self::NoSuchAdmin { admin } => format!("No admin has the number {admin}."),
            Self::NotAnAdmin { username } => format!(
                "{username} is not an active admin. Only an active admin resets a password."
            ),
            Self::PasswordHashEmpty => String::from("Type a new password."),
            Self::Database(_) => return None,
        };
        Some(TwoParts::new(NotDone::Saved, line))
    }

    /// The line: the reason and what to do; `None` for a database failure.
    pub fn line(&self) -> Option<String> {
        self.two_parts().map(|parts| parts.line)
    }

    /// The refusal as `nage user reset-password` says it at the terminal (decision 150 as the
    /// pause amended it), beside the page's two parts above: `None` for a database failure, and for the
    /// refusals the command never meets, since it finds both users and hashes the password before
    /// the reset (`NoSuchUser`, `NoSuchAdmin`, `PasswordHashEmpty`), and one's own change is the
    /// page's alone (`Deactivated`, `ChangedMeanwhile`).
    pub fn at_the_terminal(&self) -> Option<AtTheTerminal> {
        match self {
            Self::NotAnAdmin { username } => Some(AtTheTerminal::new(
                format!(
                    "{username}, who was named with --by, is not an active admin, and only an active admin can reset a password."
                ),
                "Name an active admin with --by, then run the command again.",
            )),
            Self::NoSuchUser { .. }
            | Self::Deactivated { .. }
            | Self::ChangedMeanwhile { .. }
            | Self::NoSuchAdmin { .. }
            | Self::PasswordHashEmpty
            | Self::Database(_) => None,
        }
    }
}

impl std::error::Error for PasswordChangeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Database(error) => Some(error),
            _ => None,
        }
    }
}

impl From<sqlx::Error> for PasswordChangeError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

use crate::fold;
use crate::words::{AtTheTerminal, NotDone, TwoParts};

/// A row of `users` with its stored hash, as [`user_by_username`] and [`credentials`] select it.
struct CredentialsRow {
    id: UserId,
    username: String,
    display_name: String,
    is_admin: bool,
    created_by: Option<UserId>,
    created_at: Timestamp,
    updated_by: Option<UserId>,
    updated_at: Option<Timestamp>,
    disabled_by: Option<UserId>,
    disabled_at: Option<Timestamp>,
    password_hash: String,
}

impl From<CredentialsRow> for Credentials {
    fn from(row: CredentialsRow) -> Self {
        Credentials {
            user: User {
                id: row.id,
                username: row.username,
                display_name: row.display_name,
                is_admin: row.is_admin,
                created_by: row.created_by,
                created_at: row.created_at,
                updated_by: row.updated_by,
                updated_at: row.updated_at,
                disabled_by: row.disabled_by,
                disabled_at: row.disabled_at,
            },
            password_hash: row.password_hash,
        }
    }
}

/// The user `id` with the stored hash, or `None`: what the write half of a sign-in and one's own
/// change read again inside their transaction, to compare with the credentials the password was
/// verified against (decisions 106 and 112).
pub(crate) async fn credentials(
    conn: &mut sqlx::SqliteConnection,
    id: UserId,
) -> Result<Option<Credentials>, sqlx::Error> {
    let row = sqlx::query_as!(
        CredentialsRow,
        r#"SELECT id AS "id!: UserId", username, display_name, is_admin AS "is_admin!: bool", created_by AS "created_by?: UserId", created_at AS "created_at!: Timestamp", updated_by AS "updated_by?: UserId", updated_at AS "updated_at?: Timestamp", disabled_by AS "disabled_by?: UserId", disabled_at AS "disabled_at?: Timestamp", password_hash FROM users WHERE id = ?1"#,
        id
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(Credentials::from))
}

use crate::sessions;

/// Stores `password_hash` as the password of `user` and writes `by` and `now` as who changed
/// the row and when (decision 93): one's own change names the user, a reset the admin. The
/// caller has read the user in the same transaction.
async fn store_password(
    tx: &mut WriteTransaction,
    user: UserId,
    password_hash: &str,
    by: UserId,
    now: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE users SET password_hash = ?1, updated_by = ?2, updated_at = ?3 WHERE id = ?4",
        password_hash,
        by,
        now,
        user
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The user `id` as stored after a password change or reset, which must exist.
async fn reload(tx: &mut WriteTransaction, id: UserId) -> Result<User, PasswordChangeError> {
    user(tx, id)
        .await?
        .ok_or(PasswordChangeError::Database(sqlx::Error::RowNotFound))
}
