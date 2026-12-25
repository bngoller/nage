//! The chart of accounts (SPEC 6.2, W2, INV-8 to INV-12's Core halves, decisions 92, 93, 95 and
//! 96): the five kinds and the eight system keys, the account model, and the operations that
//! create, rename, move, re-own, archive and unarchive accounts, each taking the write
//! transaction, the acting user and the instant, refusing with a message a form can show, and
//! writing the updated pair on every change. The tree is small, so every operation loads it with
//! the people of the book, one query each, and walks it in Rust (depth, descendants, cycles). In
//! one place one owner has a name once, nobody being one owner (SPEC decision 288): one judgement,
//! where a save ends. Setup alone writes system keys.

use std::fmt;
use std::str::FromStr;

use crate::fold::NameError;
use crate::storage::WriteTransaction;
use crate::timestamp::Timestamp;
use crate::users::UserId;
use crate::words::{NotDone, TwoParts};

/// The most path segments a full name may have, the root included (SPEC 6.2, INV-9).
pub const MAX_DEPTH: usize = 6;

/// An account's id: `accounts.id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, sqlx::Type)]
#[sqlx(transparent)]
pub struct AccountId(pub i64);

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// The five kinds of SPEC 6.2, stored as the singular words of schema 0002's CHECK; every
/// account inherits its root's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Asset,
    Liability,
    Equity,
    Income,
    Expense,
}

impl Kind {
    /// The five kinds in the order SPEC 6.2 names the roots.
    pub const ALL: [Kind; 5] = [
        Kind::Asset,
        Kind::Liability,
        Kind::Equity,
        Kind::Income,
        Kind::Expense,
    ];

    /// The stored text: `asset`, `liability`, `equity`, `income`, `expense`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Kind::Asset => "asset",
            Kind::Liability => "liability",
            Kind::Equity => "equity",
            Kind::Income => "income",
            Kind::Expense => "expense",
        }
    }

    /// The system key of this kind's root: `assets`, `liabilities`, `equity`, `income`,
    /// `expenses`.
    pub const fn root_key(self) -> SystemKey {
        match self {
            Kind::Asset => SystemKey::Assets,
            Kind::Liability => SystemKey::Liabilities,
            Kind::Equity => SystemKey::Equity,
            Kind::Income => SystemKey::Income,
            Kind::Expense => SystemKey::Expenses,
        }
    }

    /// The root's name at setup (SPEC 6.2): `Assets`, `Liabilities`, `Equity`, `Income`,
    /// `Expenses`.
    pub const fn root_name(self) -> &'static str {
        match self {
            Kind::Asset => "Assets",
            Kind::Liability => "Liabilities",
            Kind::Equity => "Equity",
            Kind::Income => "Income",
            Kind::Expense => "Expenses",
        }
    }

    /// The sign of SPEC 6.3 (`natural = stored × kind_sign`): +1 for Assets and Expenses, −1 for
    /// Liabilities, Income and Equity.
    pub const fn sign(self) -> i64 {
        match self {
            Kind::Asset | Kind::Expense => 1,
            Kind::Liability | Kind::Income | Kind::Equity => -1,
        }
    }

    /// Whether accounts of this kind may have an owner (SPEC 6.2: Assets and Liabilities only).
    pub const fn allows_owner(self) -> bool {
        matches!(self, Kind::Asset | Kind::Liability)
    }

    /// Whether an account of this kind is archived only at zero (INV-12 as milestone 3 slice 0
    /// narrows it): true under Assets and Liabilities, whose own live entries must sum to zero;
    /// false under Income, Expenses and Equity, archived whatever their entries sum to. The one
    /// judgement of [`archive_account`], of [`archive_refusal`] and of `nage check`'s first
    /// INV-12 query.
    pub const fn archive_needs_zero(self) -> bool {
        matches!(self, Kind::Asset | Kind::Liability)
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Kind {
    type Err = UnknownKind;

    /// Exactly one of the five stored texts.
    fn from_str(text: &str) -> Result<Kind, UnknownKind> {
        Kind::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .ok_or_else(|| UnknownKind(text.to_owned()))
    }
}

/// A text that is not one of the five kinds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownKind(pub String);

impl fmt::Display for UnknownKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown account kind {:?}", self.0)
    }
}

impl std::error::Error for UnknownKind {}

/// The eight system keys of SPEC 6.2, by which code and `check` find the system accounts after
/// a rename: the five roots and `Equity:Opening Balances`, `Equity:Valuation Changes` and
/// `Expenses:Uncategorized`. Only setup writes them (decision 92).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SystemKey {
    Assets,
    Liabilities,
    Equity,
    Income,
    Expenses,
    OpeningBalances,
    ValuationChanges,
    Uncategorized,
}

impl SystemKey {
    /// The eight keys: the roots in SPEC 6.2's order, then the three other system accounts.
    pub const ALL: [SystemKey; 8] = [
        SystemKey::Assets,
        SystemKey::Liabilities,
        SystemKey::Equity,
        SystemKey::Income,
        SystemKey::Expenses,
        SystemKey::OpeningBalances,
        SystemKey::ValuationChanges,
        SystemKey::Uncategorized,
    ];

    /// The stored text: `assets`, `liabilities`, `equity`, `income`, `expenses`,
    /// `opening_balances`, `valuation_changes`, `uncategorized`.
    pub const fn as_str(self) -> &'static str {
        match self {
            SystemKey::Assets => "assets",
            SystemKey::Liabilities => "liabilities",
            SystemKey::Equity => "equity",
            SystemKey::Income => "income",
            SystemKey::Expenses => "expenses",
            SystemKey::OpeningBalances => "opening_balances",
            SystemKey::ValuationChanges => "valuation_changes",
            SystemKey::Uncategorized => "uncategorized",
        }
    }

    /// The kind of the account the key names.
    pub const fn kind(self) -> Kind {
        match self {
            SystemKey::Assets => Kind::Asset,
            SystemKey::Liabilities => Kind::Liability,
            SystemKey::Equity | SystemKey::OpeningBalances | SystemKey::ValuationChanges => {
                Kind::Equity
            }
            SystemKey::Income => Kind::Income,
            SystemKey::Expenses | SystemKey::Uncategorized => Kind::Expense,
        }
    }

    /// The account's name at setup (SPEC 6.2); the three non-roots can be renamed afterwards.
    pub const fn name(self) -> &'static str {
        match self {
            SystemKey::OpeningBalances => "Opening Balances",
            SystemKey::ValuationChanges => "Valuation Changes",
            SystemKey::Uncategorized => "Uncategorized",
            root => root.kind().root_name(),
        }
    }

    /// The key of the root the account sits under: `None` for a root, the kind's root key for
    /// the three others.
    pub const fn parent_key(self) -> Option<SystemKey> {
        if self.is_root() {
            None
        } else {
            Some(self.kind().root_key())
        }
    }

    /// Whether the key names a root.
    pub const fn is_root(self) -> bool {
        matches!(
            self,
            SystemKey::Assets
                | SystemKey::Liabilities
                | SystemKey::Equity
                | SystemKey::Income
                | SystemKey::Expenses
        )
    }
}

impl fmt::Display for SystemKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SystemKey {
    type Err = UnknownSystemKey;

    /// Exactly one of the eight stored texts.
    fn from_str(text: &str) -> Result<SystemKey, UnknownSystemKey> {
        SystemKey::ALL
            .into_iter()
            .find(|key| key.as_str() == text)
            .ok_or_else(|| UnknownSystemKey(text.to_owned()))
    }
}

/// A text that is not one of the eight system keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownSystemKey(pub String);

impl fmt::Display for UnknownSystemKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown system key {:?}", self.0)
    }
}

impl std::error::Error for UnknownSystemKey {}

/// A row of `accounts` as the core reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: AccountId,
    /// The name as stored: normalized, never folded.
    pub name: String,
    /// `None` for a root.
    pub parent_id: Option<AccountId>,
    pub kind: Kind,
    /// `Some` for the eight system accounts.
    pub system_key: Option<SystemKey>,
    /// `None` means joint (SPEC 5.1).
    pub owner_user_id: Option<UserId>,
    /// Always false in this slice (milestone 7 sets it).
    pub is_balance_only: bool,
    /// `Some` while archived.
    pub archived_at: Option<Timestamp>,
    pub created_by: UserId,
    pub created_at: Timestamp,
    pub updated_by: UserId,
    pub updated_at: Timestamp,
}

impl Account {
    /// Whether the account is one of the five roots.
    pub fn is_root(&self) -> bool {
        self.parent_id.is_none()
    }

    /// Whether the account is one of the eight system accounts.
    pub fn is_system(&self) -> bool {
        self.system_key.is_some()
    }

    /// Whether the account is archived.
    pub fn is_archived(&self) -> bool {
        self.archived_at.is_some()
    }

    /// Whether the account may have an owner: its kind allows one ([`Kind::allows_owner`]) and it
    /// is not built in.
    pub(crate) fn may_have_owner(&self) -> bool {
        self.kind.allows_owner() && !self.is_system()
    }
}

/// What a new account is made of (W2): the name as typed, the parent, and the owner for an
/// Assets or Liabilities account (`None` means joint). The kind is the parent's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewAccount {
    pub name: String,
    pub parent: AccountId,
    pub owner: Option<UserId>,
}

/// Creates an account under `new.parent` at `now` by `by` (SPEC 6.2, W2, decision 96), stopping
/// at its first refusal: the name is normalized and checked (`Name`); the parent must exist
/// (`PlaceNotListed`) and not be archived (`ParentArchived`); the depth stays within
/// [`MAX_DEPTH`] (`TooDeep`); an owner needs an Assets or Liabilities parent
/// (`OwnerNotAllowed`) and must exist (`OwnerNotListed`), a deactivated user included (decision
/// 96: ownership is a label); the name must be new, by the fold, among the parent's children of
/// that owner, or among those without one, archived ones counted (`NameTaken`, SPEC decision 288:
/// two people may each have an account of one name in one place, and a person's may stand beside
/// a joint one). The kind is the parent's, the system key `None`,
/// the balance-only flag off, and the updated pair equals the created pair. Returns the row as
/// stored. The create form goes through [`create_from_form`], which gathers every refusal of
/// the form at once and judges the place and the owner by the form's own pick lists.
pub async fn create_account(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    new: &NewAccount,
) -> Result<Account, AccountError> {
    let tree = Tree::load(tx).await?;
    let found = tree.get(new.parent);
    let refused = Refused {
        word: found.map_or(Word::Account, |parent| Word::of(parent.kind)),
        name: None,
        action: Action::Created,
    };
    let name = fold::checked_name(&new.name).map_err(|error| AccountError::Name {
        refused: refused.clone(),
        error,
    })?;
    let (Some(parent), Some(parent_depth)) = (found, tree.depth(new.parent)) else {
        return Err(AccountError::PlaceNotListed { refused });
    };
    if parent.is_archived() {
        return Err(AccountError::ParentArchived {
            refused,
            parent: named(&tree, tree.people(), parent.id),
        });
    }
    if parent_depth >= MAX_DEPTH {
        return Err(AccountError::TooDeep {
            refused,
            depth: parent_depth.saturating_add(1),
            inside: false,
            section: tree.section_name(parent.kind),
        });
    }
    if let Some(owner) = new.owner {
        check_owner(tx, parent.kind, owner, &refused).await?;
    }
    let ends = Ends {
        name: &name,
        typed: &new.name,
        parent: Some(parent.id),
        owner: new.owner,
        account: None,
    };
    let offers = if parent.kind.allows_owner() {
        Offers::NameOrOwner
    } else {
        Offers::Name
    };
    if let Some(taken) = name_taken(&tree, &ends, &refused, offers) {
        return Err(taken);
    }
    let row = NewRow {
        name: &name,
        parent: Some(parent.id),
        kind: parent.kind,
        system_key: None,
        owner: new.owner,
    };
    insert_row(tx, by, now, row).await
}

/// Renames `account` (SPEC 6.2, W2): not a section (`Section`; the three built-in accounts may
/// be renamed, and so may an archived account); the name checked as for creation (`Name`) and
/// new, by the fold, among the siblings of the account's own owner, or among those without one
/// (`NameTaken`, SPEC decision 288), the account itself excepted, so a change
/// of case alone is allowed; an unknown id is `NoSuchAccount`. Writes the updated pair. A name
/// left as it is stored is not judged again (SPEC decision 272): a name stored before the angle
/// and the middle dot were refused keeps its sign when the rename gives it back unchanged, while
/// a new name that holds either sign is refused.
pub async fn rename_account(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    account: AccountId,
    name: &str,
) -> Result<Account, AccountError> {
    let tree = Tree::load(tx).await?;
    let current = tree.get(account).ok_or(AccountError::NoSuchAccount)?;
    let refused = tree.refused(current, Action::Renamed);
    if current.is_root() {
        return Err(AccountError::Section { refused });
    }
    let checked = if fold::normalize(name) == current.name {
        current.name.clone()
    } else {
        fold::checked_name(name).map_err(|error| AccountError::Name {
            refused: refused.clone(),
            error,
        })?
    };
    let ends = Ends {
        name: &checked,
        typed: name,
        parent: current.parent_id,
        owner: current.owner_user_id,
        account: Some(account),
    };
    if let Some(taken) = name_taken(&tree, &ends, &refused, Offers::Name) {
        return Err(taken);
    }
    write_name(tx, by, now, account, &checked).await?;
    reload(tx, account).await
}

/// Moves `account` under `new_parent` (SPEC 6.2, W2): not a section (`Section`) or a built-in
/// account (`BuiltIn`); the new parent must exist and not be a built-in account, which holds
/// nothing (`PlaceNotListed`), have the account's kind (`KindMismatch`), be neither the account
/// nor one of its descendants (`MoveUnderDescendant`) and not be archived (`ParentArchived`),
/// judged by the change form's own rule ([`move_place_refusal`]); the moved subtree's deepest leaf
/// must stay within [`MAX_DEPTH`] (`TooDeep`); the name must be new, by the fold, among the new
/// siblings of the account's own owner, or among those without one (`NameTaken`, SPEC decision
/// 288); an unknown account is `NoSuchAccount`. Writes the updated pair.
pub async fn move_account(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    account: AccountId,
    new_parent: AccountId,
) -> Result<Account, AccountError> {
    let tree = Tree::load(tx).await?;
    let moving = tree.get(account).ok_or(AccountError::NoSuchAccount)?;
    let refused = tree.refused(moving, Action::Moved);
    if moving.is_root() {
        return Err(AccountError::Section { refused });
    }
    if moving.is_system() {
        return Err(AccountError::BuiltIn { refused });
    }
    if let Some(error) = move_place_refusal(&tree, tree.people(), moving, new_parent, &refused) {
        return Err(error);
    }
    let ends = Ends {
        name: &moving.name,
        typed: &moving.name,
        parent: Some(new_parent),
        owner: moving.owner_user_id,
        account: Some(account),
    };
    if let Some(taken) = name_taken(&tree, &ends, &refused, Offers::NameOrPlace) {
        return Err(taken);
    }
    write_parent(tx, by, now, account, new_parent).await?;
    reload(tx, account).await
}

/// Sets or clears the owner of `account` (SPEC 5.1, 6.2): not a section (`Section`); an Assets
/// or Liabilities account that is not a built-in one (`OwnerNotAllowed`, which every built-in
/// account meets, all three lying under Equity and Expenses); the owner must exist
/// (`OwnerNotListed`), a deactivated user included, since ownership is a label; the new owner,
/// or nobody, must not already have an account of that name, by the fold, in that place
/// (`NameTaken`, which offers another owner first, SPEC decision 288); an unknown
/// account is `NoSuchAccount`. Writes the updated pair.
pub async fn set_owner(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    account: AccountId,
    owner: Option<UserId>,
) -> Result<Account, AccountError> {
    let tree = Tree::load(tx).await?;
    let current = tree.get(account).ok_or(AccountError::NoSuchAccount)?;
    let refused = tree.refused(current, Action::Changed);
    if current.is_root() {
        return Err(AccountError::Section { refused });
    }
    if !current.may_have_owner() {
        return Err(AccountError::OwnerNotAllowed { refused });
    }
    if let Some(owner) = owner {
        check_owner(tx, current.kind, owner, &refused).await?;
    }
    let ends = Ends {
        name: &current.name,
        typed: &current.name,
        parent: current.parent_id,
        owner,
        account: Some(account),
    };
    if let Some(taken) = name_taken(&tree, &ends, &refused, Offers::OwnerOrName) {
        return Err(taken);
    }
    write_owner(tx, by, now, account, owner).await?;
    reload(tx, account).await
}

/// Archives `account` at `now` (SPEC 6.2, INV-12's Core half): not a section (`Section`) or a
/// built-in account (`BuiltIn`); not already archived (`AlreadyArchived`, which the pages treat
/// as nothing to do); every child archived (`ChildrenNotArchived`); for a kind whose archive
/// needs zero ([`Kind::archive_needs_zero`]: Assets and Liabilities), the account's own live
/// postings summing to zero over all dates (`BalanceNotZero`, with that sum in natural sign); a
/// category or an Equity account is archived whatever its entries sum to, and none of them
/// changes; an unknown account is `NoSuchAccount`. It decides by itself, never by what
/// [`archive_refusal`] said before. The archive is stamped no earlier than the newest entry that
/// touches the account (SPEC decision 271): `archived_at` is the later of `now` and the newest
/// `created_at` of the transactions with a posting on it, live or deleted, while the updated pair
/// is `by` at `now`.
pub async fn archive_account(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    account: AccountId,
) -> Result<Account, AccountError> {
    let tree = Tree::load(tx).await?;
    if let Some(refusal) = archive_check(tx, &tree, account).await? {
        return Err(refusal);
    }
    let touching = sqlx::query_scalar!(
        r#"SELECT DISTINCT t.created_at AS "created_at!: Timestamp" FROM transactions t JOIN postings p ON p.transaction_id = t.id WHERE p.account_id = ?1"#,
        account
    )
    .fetch_all(&mut **tx)
    .await?;
    let stamp = touching.into_iter().fold(now, Ord::max);
    sqlx::query!(
        "UPDATE accounts SET archived_at = ?1, updated_by = ?2, updated_at = ?3 WHERE id = ?4",
        stamp,
        by,
        now,
        account
    )
    .execute(&mut **tx)
    .await?;
    reload(tx, account).await
}

/// Unarchives `account` (SPEC 6.2 as decision 96 reads it): archived (`NotArchived`, which the
/// pages treat as nothing to do) and its parent not archived (`ParentArchivedUnarchiveFirst`),
/// so that every child of an archived account stays archived (INV-12); an unknown account is
/// `NoSuchAccount`. Clears `archived_at` and writes the updated pair.
pub async fn unarchive_account(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    account: AccountId,
) -> Result<Account, AccountError> {
    let tree = Tree::load(tx).await?;
    if let Some(refusal) = unarchive_check(&tree, account)? {
        return Err(refusal);
    }
    sqlx::query!(
        "UPDATE accounts SET archived_at = NULL, updated_by = ?1, updated_at = ?2 WHERE id = ?3",
        by,
        now,
        account
    )
    .execute(&mut **tx)
    .await?;
    reload(tx, account).await
}

/// What [`archive_account`] would refuse for `account` at this moment, read in the caller's
/// transaction and writing nothing (the archive page looks first, milestone 3 slice 0): `None`
/// when the archive can be done now; otherwise the very refusal the operation would return,
/// `Section`, `BuiltIn`, `AlreadyArchived` (which the pages answer with the account's page),
/// `ChildrenNotArchived` or `BalanceNotZero` (Assets and Liabilities only,
/// [`Kind::archive_needs_zero`]), judged by the same checks as the operation, which share them
/// with it. An unknown account is `Err(NoSuchAccount)`.
pub async fn archive_refusal(
    conn: &mut sqlx::SqliteConnection,
    account: AccountId,
) -> Result<Option<AccountError>, AccountError> {
    let tree = Tree::load(conn).await?;
    archive_check(conn, &tree, account).await
}

/// What [`unarchive_account`] would refuse for `account` at this moment, read in the caller's
/// transaction and writing nothing (the unarchive page looks first, milestone 3 slice 0):
/// `None` when the unarchive can be done now; otherwise the very refusal the operation would
/// return, `NotArchived` (which the pages answer with the account's page) or
/// `ParentArchivedUnarchiveFirst`, judged by the same checks as the operation, which share them
/// with it. An unknown account is `Err(NoSuchAccount)`.
pub async fn unarchive_refusal(
    conn: &mut sqlx::SqliteConnection,
    account: AccountId,
) -> Result<Option<AccountError>, AccountError> {
    let tree = Tree::load(conn).await?;
    unarchive_check(&tree, account)
}

/// The one check of [`archive_account`] and [`archive_refusal`] over `tree`, the chart as read in
/// the caller's transaction, in the operation's order: `None` when `account` can be archived now,
/// otherwise its refusal: `Section`, `BuiltIn`, `AlreadyArchived`, `ChildrenNotArchived` (the
/// first live child by the list's order, named with its person), and, only for a kind whose
/// archive needs zero ([`Kind::archive_needs_zero`]), `BalanceNotZero` with the account's own
/// live entries over all dates in natural sign. An unknown account is `Err(NoSuchAccount)`.
/// Reads only.
async fn archive_check(
    conn: &mut sqlx::SqliteConnection,
    tree: &Tree,
    account: AccountId,
) -> Result<Option<AccountError>, AccountError> {
    let current = tree.get(account).ok_or(AccountError::NoSuchAccount)?;
    let refused = tree.refused(current, Action::Archived);
    if current.is_root() {
        return Ok(Some(AccountError::Section { refused }));
    }
    if current.is_system() {
        return Ok(Some(AccountError::BuiltIn { refused }));
    }
    if current.is_archived() {
        return Ok(Some(AccountError::AlreadyArchived));
    }
    if let Some(child) = tree
        .ordered_children(account)
        .into_iter()
        .find(|child| !child.is_archived())
    {
        return Ok(Some(AccountError::ChildrenNotArchived {
            child: named(tree, tree.people(), child.id),
        }));
    }
    if current.kind.archive_needs_zero() {
        let balance = balances::own_balance(conn, account).await?;
        if balance != Money::ZERO {
            let digits = book_digits(conn).await?;
            return Ok(Some(AccountError::BalanceNotZero {
                kind: current.kind,
                balance: balances::natural(balance, current.kind).unwrap_or(balance),
                digits,
            }));
        }
    }
    Ok(None)
}

/// The one check of [`unarchive_account`] and [`unarchive_refusal`] over `tree`, the chart as
/// read in the caller's transaction: `None` when `account` can be unarchived now, otherwise
/// `NotArchived` or `ParentArchivedUnarchiveFirst` (the account that holds it, named with its
/// person). An unknown account is `Err(NoSuchAccount)`. Reads only.
fn unarchive_check(tree: &Tree, account: AccountId) -> Result<Option<AccountError>, AccountError> {
    let current = tree.get(account).ok_or(AccountError::NoSuchAccount)?;
    if !current.is_archived() {
        return Ok(Some(AccountError::NotArchived));
    }
    if let Some(parent) = current
        .parent_id
        .and_then(|parent| tree.get(parent))
        .filter(|parent| parent.is_archived())
    {
        return Ok(Some(AccountError::ParentArchivedUnarchiveFirst {
            parent: named(tree, tree.people(), parent.id),
        }));
    }
    Ok(None)
}

/// The account `id`, or `None`.
pub async fn account(
    conn: &mut sqlx::SqliteConnection,
    id: AccountId,
) -> Result<Option<Account>, AccountError> {
    Ok(sqlx::query_as!(
        Account,
        r#"SELECT id AS "id!: AccountId", name, parent_id AS "parent_id?: AccountId", kind AS "kind!: Kind", system_key AS "system_key?: SystemKey", owner_user_id AS "owner_user_id?: UserId", is_balance_only AS "is_balance_only!: bool", archived_at AS "archived_at?: Timestamp", created_by AS "created_by!: UserId", created_at AS "created_at!: Timestamp", updated_by AS "updated_by!: UserId", updated_at AS "updated_at!: Timestamp" FROM accounts WHERE id = ?1"#,
        id
    )
    .fetch_optional(conn)
    .await?)
}

/// Every account, by id.
pub async fn accounts(conn: &mut sqlx::SqliteConnection) -> Result<Vec<Account>, AccountError> {
    Ok(sqlx::query_as!(
        Account,
        r#"SELECT id AS "id!: AccountId", name, parent_id AS "parent_id?: AccountId", kind AS "kind!: Kind", system_key AS "system_key?: SystemKey", owner_user_id AS "owner_user_id?: UserId", is_balance_only AS "is_balance_only!: bool", archived_at AS "archived_at?: Timestamp", created_by AS "created_by!: UserId", created_at AS "created_at!: Timestamp", updated_by AS "updated_by!: UserId", updated_at AS "updated_at!: Timestamp" FROM accounts ORDER BY id"#
    )
    .fetch_all(conn)
    .await?)
}

/// The children of `parent`, by id (archived ones included).
pub async fn children(
    conn: &mut sqlx::SqliteConnection,
    parent: AccountId,
) -> Result<Vec<Account>, AccountError> {
    Ok(sqlx::query_as!(
        Account,
        r#"SELECT id AS "id!: AccountId", name, parent_id AS "parent_id?: AccountId", kind AS "kind!: Kind", system_key AS "system_key?: SystemKey", owner_user_id AS "owner_user_id?: UserId", is_balance_only AS "is_balance_only!: bool", archived_at AS "archived_at?: Timestamp", created_by AS "created_by!: UserId", created_at AS "created_at!: Timestamp", updated_by AS "updated_by!: UserId", updated_at AS "updated_at!: Timestamp" FROM accounts WHERE parent_id = ?1 ORDER BY id"#,
        parent
    )
    .fetch_all(conn)
    .await?)
}

/// The system account `key` names (SPEC 6.2), found by its key whatever its name;
/// `MissingSystemAccount` when it is absent (INV-11 broken).
pub async fn system_account(
    conn: &mut sqlx::SqliteConnection,
    key: SystemKey,
) -> Result<Account, AccountError> {
    sqlx::query_as!(
        Account,
        r#"SELECT id AS "id!: AccountId", name, parent_id AS "parent_id?: AccountId", kind AS "kind!: Kind", system_key AS "system_key?: SystemKey", owner_user_id AS "owner_user_id?: UserId", is_balance_only AS "is_balance_only!: bool", archived_at AS "archived_at?: Timestamp", created_by AS "created_by!: UserId", created_at AS "created_at!: Timestamp", updated_by AS "updated_by!: UserId", updated_at AS "updated_at!: Timestamp" FROM accounts WHERE system_key = ?1"#,
        key
    )
    .fetch_optional(conn)
    .await?
    .ok_or(AccountError::MissingSystemAccount(key))
}

/// The full name of `id` ([`crate::full_name::of`]): the parts from the root down, joined with a
/// colon, such as `Expenses:Food:Groceries`, each part that has an owner with its person, such as
/// `Assets:Chequing · sam` (SPEC 6.2, decision 289); `NoSuchAccount` for an unknown id.
pub async fn full_name(
    conn: &mut sqlx::SqliteConnection,
    id: AccountId,
) -> Result<String, AccountError> {
    full_name::of(conn, id).await
}

/// The account whose full name is `full_name` ([`crate::full_name::resolve`]): each part matched
/// by the fold against the children of the previous one (so `expenses:food` finds
/// `Expenses:Food`), with its person after a middle dot or without, archived accounts included;
/// `None` when a part is empty or matches nothing; `NameShared` when a part does not say which
/// of two accounts is meant.
pub async fn resolve(
    conn: &mut sqlx::SqliteConnection,
    full_name: &str,
) -> Result<Option<Account>, AccountError> {
    let tree = Tree::load(conn).await?;
    full_name::resolve(&tree, full_name)
}

/// The word the pages use for an account (decision 129): "category" under Income and
/// Expenses, "account" under Assets, Liabilities and Equity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    Account,
    Category,
}

impl Word {
    /// The word for an account of `kind`.
    pub const fn of(kind: Kind) -> Word {
        match kind {
            Kind::Income | Kind::Expense => Word::Category,
            Kind::Asset | Kind::Liability | Kind::Equity => Word::Account,
        }
    }

    /// `account` or `category`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Word::Account => "account",
            Word::Category => "category",
        }
    }

    /// The word with its article: `an account` or `a category`.
    pub const fn with_article(self) -> &'static str {
        match self {
            Word::Account => "an account",
            Word::Category => "a category",
        }
    }

    /// The plural: `accounts` or `categories`.
    pub const fn plural(self) -> &'static str {
        match self {
            Word::Account => "accounts",
            Word::Category => "categories",
        }
    }

    /// The word with a capital: `Account` or `Category`.
    pub const fn capitalized(self) -> &'static str {
        match self {
            Word::Account => "Account",
            Word::Category => "Category",
        }
    }
}

impl fmt::Display for Word {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The operation an account refusal refused (decision 136), which gives what was not done
/// ([`Action::not_done`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Created,
    Renamed,
    Moved,
    /// Its owner was to change.
    Changed,
    Archived,
    Unarchived,
}

impl Action {
    /// The past participle: `created`, `renamed`, `moved`, `changed`, `archived`,
    /// `unarchived`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Action::Created => "created",
            Action::Renamed => "renamed",
            Action::Moved => "moved",
            Action::Changed => "changed",
            Action::Archived => "archived",
            Action::Unarchived => "unarchived",
        }
    }

    /// What a refusal of this operation says was not done: `Not created.` for a new account,
    /// `Not saved.` for a rename, a move and a change of owner, `Not archived.` and `Not
    /// unarchived.`.
    pub const fn not_done(self) -> NotDone {
        match self {
            Action::Created => NotDone::Created,
            Action::Renamed | Action::Moved | Action::Changed => NotDone::Saved,
            Action::Archived => NotDone::Archived,
            Action::Unarchived => NotDone::Unarchived,
        }
    }
}

/// What an account refusal needs of the account it refused (decision 136): its word, its own
/// name and the operation, which gives what was not done. A new account has no name yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub word: Word,
    /// The account's own name as stored (a section's, such as `Assets`, or a built-in
    /// account's, such as `Opening Balances`, which their lines name); `None` for an account not
    /// yet created.
    pub name: Option<String>,
    pub action: Action,
}

impl Refused {
    /// What was not done ([`Action::not_done`]).
    pub const fn not_done(&self) -> NotDone {
        self.action.not_done()
    }

    /// The account's own name, or an empty text for an account not yet created.
    fn own_name(&self) -> &str {
        self.name.as_deref().unwrap_or_default()
    }
}

/// What the line for a name in use offers to change (SPEC decision 288): what the form, or the
/// operation, can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offers {
    /// The name alone: a rename, a category, the form that holds the name alone.
    Name,
    /// The name or the place: a move outside a form ([`move_account`]), whatever the account, and a
    /// form without an Owner box whose save moves a category or an account under Equity.
    NameOrPlace,
    /// The name or the owner: a form with an Owner box, or a new account that may have an owner.
    NameOrOwner,
    /// The name, the place or the owner: a form with an Owner box whose save moves the account.
    NamePlaceOrOwner,
    /// The owner first: a save that changes the owner alone, whose line always says whose the other
    /// account is.
    OwnerOrName,
}

impl Offers {
    /// The line's ending, `archived` when the other account is archived and can be brought back.
    fn ending(self, archived: bool) -> &'static str {
        match (self, archived) {
            (Self::Name, false) => "Pick another name.",
            (Self::Name, true) => "Pick another name, or unarchive that one.",
            (Self::NameOrPlace, false) => "Pick another name or another place.",
            (Self::NameOrPlace, true) => {
                "Pick another name or another place, or unarchive that one."
            }
            (Self::NameOrOwner, false) => "Pick another name or owner.",
            (Self::NameOrOwner, true) => "Pick another name or owner, or unarchive that one.",
            (Self::NamePlaceOrOwner, false) => "Pick another name, place or owner.",
            (Self::NamePlaceOrOwner, true) => {
                "Pick another name, place or owner, or unarchive that one."
            }
            (Self::OwnerOrName, false) => "Pick another owner or name.",
            (Self::OwnerOrName, true) => "Pick another owner or name, or unarchive that one.",
        }
    }
}

/// Why an account operation was refused (SPEC 6.2, W2, decisions 96 and 136), a refusal in two
/// parts (decision 248 as milestone 3 slice 0 builds it): what was not done
/// ([`AccountError::not_done`]) and the line ([`AccountError::line`]), the reason and what to do
/// in the fewest words, which stands under its box on a form; `Display` writes the two joined by
/// one space, `Not created. Type a name.` A line never names the account refused, which the page
/// shows; another account is named by its own name with its person (`Emergency fund · Sam`), a
/// section by its name, never by a place with colons; only the line for a name in use, which names
/// the place first, writes the account that has the name as the last part of that place
/// ([`crate::chart::write_place`]: `Coins` for Alex's own inside Alex's Wallet, `Coins · Joint` for
/// a joint one there, SPEC decision 288), and under Owner always with its person or Joint; a line
/// says "category" under Income and Expenses (decision 129). `NoSuchAccount` is answered by the
/// page for an unknown address, which never prints the number (decision 136 amending 102), and has
/// the line alone;
/// `NameShared`, the refusal of a lookup by a full name, stands on no page and has no parts
/// either, its `Display` the whole sentence; `MissingSystemAccount` and `Database` are failures,
/// not refusals, and have no parts.
#[derive(Debug)]
pub enum AccountError {
    /// The name is refused by the name rules; the line is the name box's
    /// ([`NameError::line`]).
    Name { refused: Refused, error: NameError },
    /// A sibling of the same owner, archived or not, has this name ignoring case where the save
    /// ends (SPEC decision 288).
    NameTaken {
        refused: Refused,
        /// Who has it: the section's name, or the account's own name with its person
        /// (`Wallet · Alex`), as a sentence names it.
        holder: String,
        /// The sibling as the last part of its place is written: its name as stored, with its
        /// person where its owner differs from the part before it (`Chequing · Sam`), bare where it
        /// does not (`Coins`, Alex's own inside Alex's Wallet), and with Joint for a joint one
        /// inside a person's account (`Coins · Joint`); where `offers` is `OwnerOrName`, with its
        /// person or Joint in every case (`Coins · Alex`, `Chequing · Joint`).
        name: String,
        /// Whether the sibling is archived: the line then offers to unarchive it.
        archived: bool,
        /// Whether what was typed differs from the sibling's name by capitals or spaces, so that
        /// the rule is the cause and the line says it.
        capitals: bool,
        /// What the line offers to change.
        offers: Offers,
    },
    /// A full name given to [`resolve`] has a part that more than one account answers to (SPEC
    /// decision 289): the first match never wins. No page and no command shows it before
    /// milestone 4, which words its three lines.
    NameShared {
        /// What was asked, up to the shared part.
        asked: String,
        /// How each of the accounts is asked for, joint first, then by person.
        candidates: Vec<String>,
    },
    /// No account has this id.
    NoSuchAccount,
    /// The place chosen is not one the form's pick list offers: a number no account has, or
    /// that is not a well-formed number, a place in another section, another section, a
    /// built-in account (the pause's P3 and P9: Nage deletes no account, so "no longer exists"
    /// is never true).
    PlaceNotListed { refused: Refused },
    /// The owner chosen is not one the form's pick list offers: a number no user has, or that
    /// is not a well-formed number, or a deactivated user who is not the account's saved owner
    /// (the pause's P3 and P9).
    OwnerNotListed { refused: Refused },
    /// The account was archived after a full change form was shown, and the save changes its
    /// place or its owner (the pause's P4): only its name can be changed now. It belongs to no
    /// box of the form and shows at the top; `kind` words it (an account's or a category's).
    ArchivedMeanwhile { kind: Kind },
    /// Every refusal of one form at once (the pause's P3): the create form's, from
    /// [`create_from_form`].
    Form(Box<FormRefusals>),
    /// The parent is archived: nothing live is created or moved under it. `parent` is its own
    /// name with its person, as a sentence names it.
    ParentArchived { refused: Refused, parent: String },
    /// A root (one of the five sections) is never renamed, moved, archived or given an owner;
    /// the line names it by `refused`'s name.
    Section { refused: Refused },
    /// A built-in (system) account other than a root is never moved or archived; the line names
    /// it by `refused`'s name.
    BuiltIn { refused: Refused },
    /// The new parent is the account itself (`itself`) or one of its descendants.
    MoveUnderDescendant { refused: Refused, itself: bool },
    /// The result would be `depth` segments deep, more than [`MAX_DEPTH`]; `inside` when the
    /// deepest account is one inside the moved account rather than the account itself;
    /// `section` is the name of the form's own section, which the count includes.
    TooDeep {
        refused: Refused,
        depth: usize,
        inside: bool,
        section: String,
    },
    /// The new parent is in another section, which only a crafted form sends: `section` is the
    /// name of the account's own section, where a place must be picked.
    KindMismatch { refused: Refused, section: String },
    /// Only Assets and Liabilities accounts that are not roots or system accounts have owners.
    OwnerNotAllowed { refused: Refused },
    /// A child is not archived: `child` is its own name with its person.
    ChildrenNotArchived { child: String },
    /// The account's own live postings over all dates sum to `balance` (natural sign), not
    /// zero, under Assets or Liabilities ([`Kind::archive_needs_zero`]); the sign says which
    /// way it stands (it holds, or is overdrawn; is owed, or is in credit), and the line writes
    /// the figure without a minus.
    BalanceNotZero {
        kind: Kind,
        balance: Money,
        digits: MinorDigits,
    },
    /// The account is archived already.
    AlreadyArchived,
    /// The account is not archived.
    NotArchived,
    /// The parent is archived: unarchive it first. `parent` is its own name with its person.
    ParentArchivedUnarchiveFirst { parent: String },
    /// A system account is missing (INV-11 broken).
    MissingSystemAccount(SystemKey),
    /// Any database failure.
    Database(sqlx::Error),
}

impl AccountError {
    /// What was not done: `Not created.`, `Not saved.`, `Not archived.` or `Not unarchived.`;
    /// for a whole form, that of its refusals ([`FormRefusals::not_done`]); `None` for
    /// `NoSuchAccount`, whose sentence is the line alone, and for a failure.
    pub fn not_done(&self) -> Option<NotDone> {
        match self {
            Self::Name { refused, .. }
            | Self::NameTaken { refused, .. }
            | Self::PlaceNotListed { refused }
            | Self::OwnerNotListed { refused }
            | Self::ParentArchived { refused, .. }
            | Self::Section { refused }
            | Self::BuiltIn { refused }
            | Self::MoveUnderDescendant { refused, .. }
            | Self::TooDeep { refused, .. }
            | Self::KindMismatch { refused, .. }
            | Self::OwnerNotAllowed { refused } => Some(refused.not_done()),
            Self::ArchivedMeanwhile { .. } => Some(NotDone::Saved),
            Self::Form(refusals) => refusals.not_done(),
            Self::ChildrenNotArchived { .. }
            | Self::BalanceNotZero { .. }
            | Self::AlreadyArchived => Some(NotDone::Archived),
            Self::NotArchived | Self::ParentArchivedUnarchiveFirst { .. } => {
                Some(NotDone::Unarchived)
            }
            Self::NoSuchAccount
            | Self::NameShared { .. }
            | Self::MissingSystemAccount(_)
            | Self::Database(_) => None,
        }
    }

    /// The line: the reason and what to do, which a form shows under its box and a page
    /// without a box shows after what was not done (the archive page writes `Not yet.` in front
    /// of it instead). `None` for a whole form, whose lines are its boxes' ([`FormRefusals`]),
    /// for a lookup's `NameShared`, which stands under no box, and for a failure.
    pub fn line(&self) -> Option<String> {
        Some(match self {
            Self::Name { error, .. } => error.line(),
            Self::NameTaken {
                holder,
                name,
                archived,
                capitals,
                offers,
                ..
            } => {
                let mut line = if *archived {
                    format!("{holder} already has {name}, which is archived.")
                } else {
                    format!("{holder} already has {name}.")
                };
                if *capitals {
                    line.push_str(" Capitals and extra spaces do not count.");
                }
                line.push(' ');
                line.push_str(offers.ending(*archived));
                line
            }
            Self::NoSuchAccount => {
                String::from("No account has that number. Pick one from Accounts.")
            }
            Self::PlaceNotListed { .. } => String::from("Pick a place from the list."),
            Self::OwnerNotListed { .. } => String::from("Pick Joint or a name from the list."),
            Self::ArchivedMeanwhile { kind } => String::from(match Word::of(*kind) {
                Word::Account => {
                    "This account was archived while you were working, so only its name can change now. Unarchive it first to move it or change its owner."
                }
                Word::Category => {
                    "This category was archived while you were working, so only its name can change now. Unarchive it first to move it."
                }
            }),
            Self::ParentArchived { parent, .. } => {
                format!("{parent} is archived. Pick another place, or unarchive that one first.")
            }
            Self::Section { refused } => format!(
                "{} is one of the five sections, which stay as they are.",
                refused.own_name()
            ),
            Self::BuiltIn { refused } => match refused.action {
                Action::Archived => format!("Nage itself uses {}.", refused.own_name()),
                _ => format!(
                    "Nage itself uses {}, so it stays where it is.",
                    refused.own_name()
                ),
            },
            Self::MoveUnderDescendant { refused, itself } => {
                String::from(match (*itself, refused.word) {
                    (true, Word::Account) => {
                        "An account cannot go inside itself. Pick another place."
                    }
                    (true, Word::Category) => {
                        "A category cannot go inside itself. Pick another place."
                    }
                    (false, Word::Account) => {
                        "That place is inside this account. Pick another place."
                    }
                    (false, Word::Category) => {
                        "That place is inside this category. Pick another place."
                    }
                })
            }
            Self::TooDeep {
                refused,
                depth,
                inside,
                section,
            } => {
                if *inside {
                    let below = match refused.word {
                        Word::Account => "sub-accounts",
                        Word::Category => "sub-categories",
                    };
                    format!(
                        "Too deep. Its {below} would reach level {depth}, and {MAX_DEPTH} is the most, counting {section}. Pick a place higher up."
                    )
                } else {
                    format!(
                        "Too deep. That would be level {depth}, and {MAX_DEPTH} is the most, counting {section}. Pick a place higher up."
                    )
                }
            }
            Self::KindMismatch { section, .. } => format!("Pick a place under {section}."),
            Self::OwnerNotAllowed { .. } => {
                String::from("Only accounts under Assets and Liabilities have an owner.")
            }
            Self::ChildrenNotArchived { child } => {
                format!("{child} inside it is not archived. Archive that one first.")
            }
            Self::BalanceNotZero {
                kind,
                balance,
                digits,
            } => {
                let written = balance.display(*digits).to_string();
                let figure = written.trim_start_matches('-');
                let below_zero = *balance < Money::ZERO;
                let stands = match (kind, below_zero) {
                    (Kind::Liability, false) => format!("{figure} is owed on it"),
                    (Kind::Liability, true) => format!("It is in credit by {figure}"),
                    (_, false) => format!("It holds {figure}"),
                    (_, true) => format!("It is overdrawn by {figure}"),
                };
                format!("{stands}, and only an account at zero can be archived.")
            }
            Self::AlreadyArchived => String::from("It is archived already."),
            Self::NotArchived => String::from("It is not archived."),
            Self::ParentArchivedUnarchiveFirst { parent } => {
                format!("{parent}, which holds it, is archived. Unarchive that one first.")
            }
            Self::Form(_)
            | Self::NameShared { .. }
            | Self::MissingSystemAccount(_)
            | Self::Database(_) => return None,
        })
    }

    /// What was not done and the line, for a refusal that has a line; `None` for a whole form
    /// and for a failure.
    pub fn two_parts(&self) -> Option<TwoParts> {
        let line = self.line()?;
        Some(match self.not_done() {
            Some(not_done) => TwoParts::new(not_done, line),
            None => TwoParts::line_alone(line),
        })
    }
}

impl fmt::Display for AccountError {
    /// The core's own sentence: what was not done and the line, one space apart (a number no
    /// account has: the line alone); for a whole form, [`FormRefusals`]'s; a failure as it is.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(parts) = self.two_parts() {
            return write!(f, "{parts}");
        }
        match self {
            Self::Form(refusals) => write!(f, "{refusals}"),
            Self::NameShared { asked, candidates } => {
                let ways = match candidates.as_slice() {
                    [first @ .., last] if !first.is_empty() => {
                        format!("{} or {last}", first.join(", "))
                    }
                    all => all.concat(),
                };
                write!(
                    f,
                    "More than one account is named {asked}. Name the one you mean: {ways}."
                )
            }
            Self::MissingSystemAccount(key) => write!(f, "the system account {key} is missing"),
            Self::Database(error) => write!(f, "database error: {error}"),
            _ => Ok(()),
        }
    }
}

impl std::error::Error for AccountError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Name { error, .. } => Some(error),
            Self::Database(error) => Some(error),
            _ => None,
        }
    }
}

/// Every refusal of one form at once (decisions 132 and 134, the pause's P3, the maintainer's
/// ruling "Every problem at once"): at most one per box, each shown under its box, in the order
/// name, inside, owner. The name box holds the first broken name rule, else the name taken
/// where the form ends, which is left out when the place or the owner itself is refused, under its
/// box or at the top; a save
/// that changes the owner alone has the name taken under Owner (SPEC decision 288). A refusal that
/// belongs to no box of the form (P4's archived meanwhile, and an owner sent for a category or an
/// account under Equity, whose form has no Owner box) is `top`, shown alone at the top of
/// the form with what was not done; otherwise the top says what was not done and how many boxes
/// need a change ([`FormRefusals::top_line`]), and each box shows its line
/// ([`AccountError::line`]).
#[derive(Debug, Default)]
pub struct FormRefusals {
    pub top: Option<AccountError>,
    pub name: Option<AccountError>,
    pub inside: Option<AccountError>,
    pub owner: Option<AccountError>,
}

impl FormRefusals {
    /// Whether no box was refused.
    pub fn is_empty(&self) -> bool {
        self.top.is_none() && self.name.is_none() && self.inside.is_none() && self.owner.is_none()
    }

    /// How many boxes are refused: 0 to 3, the top's refusal not counted.
    pub fn boxes(&self) -> usize {
        [&self.name, &self.inside, &self.owner]
            .into_iter()
            .filter(|refusal| refusal.is_some())
            .count()
    }

    /// What was not done: the first refusal's, the top's first (every refusal of one form says
    /// the same: `Not created.` on the create form, `Not saved.` on the change form).
    pub fn not_done(&self) -> Option<NotDone> {
        [&self.top, &self.name, &self.inside, &self.owner]
            .into_iter()
            .flatten()
            .find_map(AccountError::not_done)
    }

    /// The line at the top of the form: the top's refusal, what was not done and its line,
    /// when there is one; otherwise what was not done and how many boxes need a change, `Not
    /// created. Two boxes need a change.`; `None` when nothing is refused.
    pub fn top_line(&self) -> Option<String> {
        if let Some(top) = &self.top {
            return Some(top.to_string());
        }
        let count = self.boxes();
        if count == 0 {
            return None;
        }
        self.not_done()
            .map(|not_done| not_done.boxes_need_a_change(count))
    }
}

impl fmt::Display for FormRefusals {
    /// The texts in the order the form shows them, one space apart: the top line, then each
    /// refused box's line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let texts: Vec<String> = self
            .top_line()
            .into_iter()
            .chain(
                [&self.name, &self.inside, &self.owner]
                    .into_iter()
                    .flatten()
                    .filter_map(AccountError::line),
            )
            .collect();
        f.write_str(&texts.join(" "))
    }
}

/// One box of a form as a request sends it (the pause's P2, P3 and P6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent<T> {
    /// The request does not carry the box, or the page's form has no such box (the handler
    /// reads only the boxes its form has): on the change form an unchanged box, on the create
    /// form an empty one (directly under the section, Joint).
    Absent,
    /// The box's value, a number parsed as Nage prints it.
    Value(T),
    /// A value that is not a well-formed number: refused under its box as not in the list, and,
    /// as a value the form showed, equal to nothing saved.
    Malformed,
}

/// The boxes of an account form as a request sends them: the name, the place it goes inside
/// and the owner (`Value(None)` for Joint). The change form also sends back, in hidden fields,
/// the values it showed (decision 134).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentBoxes {
    pub name: Sent<String>,
    pub inside: Sent<AccountId>,
    pub owner: Sent<Option<UserId>>,
}

/// Creates an account from the create form of the section `under` (decision 132; the pause's
/// P3 and P6), by `by` at `now`, in `tx`: the name always; `inside` absent means directly under
/// the section; `owner` is read only under Assets and Liabilities, and absent means Joint. The
/// place and the owner are judged by the same function as the form's pick lists
/// ([`crate::chart::new_form`]), so the list and the check cannot differ: a number no account
/// has, a malformed one, a place in another section, another section or a built-in account is
/// `PlaceNotListed` under Inside; an archived place `ParentArchived`; a place at the sixth level
/// `TooDeep`; an owner no user is, a malformed one or a deactivated user `OwnerNotListed` under
/// Owner; an owner sent under Income or Expenses `OwnerNotAllowed` at the form's top, since that
/// form has no Owner box; a name that the owner sent, or nobody for Joint, already has in that
/// place `NameTaken` under Name, judged only when neither the name nor the place nor the owner,
/// the owner sent for a category included, is refused, since what the save would leave is not
/// known otherwise (SPEC decision 288). Every refusal is gathered
/// before anything is written (decision 99) and returned at once as `AccountError::Form`;
/// otherwise it creates as [`create_account`] does.
pub async fn create_from_form(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    under: Kind,
    sent: &SentBoxes,
) -> Result<Account, AccountError> {
    let tree = Tree::load(tx).await?;
    let section = tree
        .root_of(under)
        .ok_or(AccountError::MissingSystemAccount(under.root_key()))?;
    let people = tree.people();
    let refused = Refused {
        word: Word::of(under),
        name: None,
        action: Action::Created,
    };
    let mut refusals = FormRefusals::default();
    let typed = match &sent.name {
        Sent::Value(name) => name.as_str(),
        Sent::Absent | Sent::Malformed => "",
    };
    let name = match fold::checked_name(typed) {
        Ok(name) => Some(name),
        Err(error) => {
            refusals.name = Some(AccountError::Name {
                refused: refused.clone(),
                error,
            });
            None
        }
    };
    let place = match sent.inside {
        Sent::Absent => Some(section.id),
        Sent::Value(target) => match create_place_refusal(&tree, people, under, target, &refused) {
            None => Some(target),
            Some(error) => {
                refusals.inside = Some(error);
                None
            }
        },
        Sent::Malformed => {
            refusals.inside = Some(AccountError::PlaceNotListed {
                refused: refused.clone(),
            });
            None
        }
    };
    let owner = match sent.owner {
        Sent::Absent | Sent::Value(None) => None,
        Sent::Value(Some(_)) | Sent::Malformed if !under.allows_owner() => {
            // No page's form has an Owner box here: the refusal is the form's top, never a box,
            // so the count never counts a box the form does not have (words.md section 10).
            refusals.top = Some(AccountError::OwnerNotAllowed {
                refused: refused.clone(),
            });
            None
        }
        Sent::Value(Some(owner)) => {
            if owner_offered(people, owner, None) {
                Some(owner)
            } else {
                refusals.owner = Some(AccountError::OwnerNotListed {
                    refused: refused.clone(),
                });
                None
            }
        }
        Sent::Malformed => {
            refusals.owner = Some(AccountError::OwnerNotListed {
                refused: refused.clone(),
            });
            None
        }
    };
    if let (Some(name), Some(place), true) = (&name, place, refusals.is_empty()) {
        let ends = Ends {
            name,
            typed,
            parent: Some(place),
            owner,
            account: None,
        };
        let offers = if under.allows_owner() {
            Offers::NameOrOwner
        } else {
            Offers::Name
        };
        refusals.name = name_taken(&tree, &ends, &refused, offers);
    }
    let (Some(name), Some(place)) = (name, place) else {
        return Err(AccountError::Form(Box::new(refusals)));
    };
    if !refusals.is_empty() {
        return Err(AccountError::Form(Box::new(refusals)));
    }
    let row = NewRow {
        name: &name,
        parent: Some(place),
        kind: under,
        system_key: None,
        owner,
    };
    insert_row(tx, by, now, row).await
}

/// Why the create form of the section of `kind` does not offer `target` as the place a new
/// account goes inside (decision 132, the pause's P3 and P5), or `None` when its list offers
/// it: the one judgement of both the form's list ([`crate::chart::new_form`]) and its check
/// ([`create_from_form`]). The section itself is offered; a number no account has, a place in
/// another section, another section and a built-in account are `PlaceNotListed`; an archived
/// place `ParentArchived`, named with its person as `people` names it ([`named`]); a place at
/// the sixth level `TooDeep`.
pub(crate) fn create_place_refusal(
    tree: &Tree,
    people: &[User],
    kind: Kind,
    target: AccountId,
    refused: &Refused,
) -> Option<AccountError> {
    let not_listed = || {
        Some(AccountError::PlaceNotListed {
            refused: refused.clone(),
        })
    };
    let Some(place) = tree.get(target) else {
        return not_listed();
    };
    if place.kind != kind {
        return not_listed();
    }
    if place.is_root() {
        return None;
    }
    if place.is_system() {
        return not_listed();
    }
    let Some(depth) = tree.depth(target) else {
        return not_listed();
    };
    if place.is_archived() {
        return Some(AccountError::ParentArchived {
            refused: refused.clone(),
            parent: named(tree, people, target),
        });
    }
    if depth >= MAX_DEPTH {
        return Some(AccountError::TooDeep {
            refused: refused.clone(),
            depth: depth.saturating_add(1),
            inside: false,
            section: tree.section_name(kind),
        });
    }
    None
}

/// Why `moving` cannot go inside `target` (decision 134, the pause's P3 and P5), or `None` when
/// it can: the one judgement of the change form's list ([`crate::chart::edit_form`]), of its
/// check ([`change_account`]) and of [`move_account`]. A number no account has and a built-in
/// account, which holds nothing, are `PlaceNotListed`; a place in another section, or another
/// section, `KindMismatch`; the account itself or a place inside it `MoveUnderDescendant`; an
/// archived place `ParentArchived`; a place where the account, with what is inside it, would
/// pass six levels `TooDeep`. The account's own section is a place it can go; `KindMismatch` and
/// `TooDeep` name that section, `ParentArchived` the place with its person as `people` names it
/// ([`named`]).
pub(crate) fn move_place_refusal(
    tree: &Tree,
    people: &[User],
    moving: &Account,
    target: AccountId,
    refused: &Refused,
) -> Option<AccountError> {
    let not_listed = || {
        Some(AccountError::PlaceNotListed {
            refused: refused.clone(),
        })
    };
    let Some(place) = tree.get(target) else {
        return not_listed();
    };
    if place.is_system() && !place.is_root() {
        return not_listed();
    }
    if place.kind != moving.kind {
        return Some(AccountError::KindMismatch {
            refused: refused.clone(),
            section: tree.section_name(moving.kind),
        });
    }
    if tree.is_descendant(target, moving.id) {
        return Some(AccountError::MoveUnderDescendant {
            refused: refused.clone(),
            itself: target == moving.id,
        });
    }
    if place.is_archived() {
        return Some(AccountError::ParentArchived {
            refused: refused.clone(),
            parent: named(tree, people, target),
        });
    }
    let Some(depth) = tree.depth(target) else {
        return not_listed();
    };
    let height = tree.height(moving.id);
    let deepest = depth.saturating_add(height);
    if deepest > MAX_DEPTH {
        return Some(AccountError::TooDeep {
            refused: refused.clone(),
            depth: deepest,
            inside: height > 1,
            section: tree.section_name(moving.kind),
        });
    }
    None
}

/// An account as a sentence names it that does not name its place (milestone 3 slice 0, words.md
/// section 2.4): a section by its own name; any other by its own name with its person
/// ([`crate::chart::name_with_person`] on the last of [`crate::chart::place_parts`]), a joint one
/// or a category bare; an empty text for an unknown id or a broken chain. In the line for a name
/// in use it writes the place, and [`name_taken`] says how the account that has the name is written
/// (SPEC decision 288).
pub(crate) fn named(tree: &Tree, people: &[User], id: AccountId) -> String {
    match tree.get(id) {
        Some(account) if account.is_root() => account.name.clone(),
        _ => crate::chart::place_parts(tree, people, id)
            .last()
            .map(crate::chart::name_with_person)
            .unwrap_or_default(),
    }
}

/// The name, the place and the owner a save would leave (SPEC decision 288), by which alone a name
/// in use is judged.
struct Ends<'a> {
    /// The name, checked and normalized.
    name: &'a str,
    /// The name as typed, or as saved where the save leaves it, which says whether only capitals
    /// or spaces differ from the name in use.
    typed: &'a str,
    parent: Option<AccountId>,
    owner: Option<UserId>,
    /// The account itself, which is never its own sibling; `None` for a new one.
    account: Option<AccountId>,
}

/// The refusal of a name in use where a save `ends`, or `None`: the one judgement of
/// [`create_account`], [`create_from_form`], [`rename_account`], [`move_account`], [`set_owner`] and
/// [`change_account`] (SPEC decision 288). `refused` is the refusal's first part and `offers` what
/// its line offers to change. The line names the place as a sentence does ([`named`]) and the
/// account that has the name as the last part of that place is written
/// ([`crate::chart::last_part`]); a line about the owner alone (`Offers::OwnerOrName`) names that
/// account with its person or Joint in every case ([`crate::chart::name_with_owner`]), since the bare
/// name reads as the account on the form, which has that name too.
fn name_taken(
    tree: &Tree,
    ends: &Ends<'_>,
    refused: &Refused,
    offers: Offers,
) -> Option<AccountError> {
    let folded = fold::fold(ends.name);
    let other = tree.name_in_use(ends.parent, &folded, ends.owner, ends.account)?;
    let parts = crate::chart::place_parts(tree, tree.people(), other.id);
    let name = match offers {
        Offers::OwnerOrName => parts
            .last()
            .map(crate::chart::name_with_owner)
            .unwrap_or_default(),
        _ => crate::chart::last_part(&parts),
    };
    Some(AccountError::NameTaken {
        refused: refused.clone(),
        holder: ends
            .parent
            .map(|parent| named(tree, tree.people(), parent))
            .unwrap_or_default(),
        name,
        archived: other.is_archived(),
        capitals: capitals_or_spaces_differ(ends.typed, &other.name),
        offers,
    })
}

/// Whether a pick list offers `user` as an owner of an account whose saved owner is
/// `saved_owner` (decision 132, the pause's P3 and P5): an active user, or the account's own
/// owner while deactivated. The one judgement of the lists ([`crate::chart`]) and of the
/// forms' checks.
pub(crate) fn owner_offered(users: &[User], user: UserId, saved_owner: Option<UserId>) -> bool {
    users
        .iter()
        .find(|candidate| candidate.id == user)
        .is_some_and(|candidate| candidate.is_enabled() || Some(candidate.id) == saved_owner)
}

impl From<sqlx::Error> for AccountError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

use std::collections::BTreeMap;

use crate::fold;

/// The whole chart, loaded at once and walked in Rust: depth, descendants, cycles, full
/// names and sibling names. The account pages' models ([`crate::chart`]) walk the same tree. It
/// holds the people of the book too, who name and order the accounts that have an owner.
pub(crate) struct Tree {
    by_id: BTreeMap<AccountId, Account>,
    people: Vec<User>,
    owners: OwnerOrder,
}

impl Tree {
    /// Every account and every user, read through `conn`.
    pub(crate) async fn load(conn: &mut sqlx::SqliteConnection) -> Result<Tree, AccountError> {
        let all = accounts(&mut *conn).await?;
        let people = users::users(conn).await?;
        Ok(Tree::from_accounts(all, people))
    }

    /// The tree of `all`, the accounts as read, and `people`, every user of the book.
    pub(crate) fn from_accounts(all: impl IntoIterator<Item = Account>, people: Vec<User>) -> Tree {
        Tree {
            by_id: all
                .into_iter()
                .map(|account| (account.id, account))
                .collect(),
            owners: OwnerOrder::of(&people),
            people,
        }
    }

    /// Every user of the book, active and deactivated, in the order they were created.
    pub(crate) fn people(&self) -> &[User] {
        &self.people
    }

    /// The root of `kind`, found by its system key whatever its name.
    pub(crate) fn root_of(&self, kind: Kind) -> Option<&Account> {
        let key = kind.root_key();
        self.by_id
            .values()
            .find(|account| account.system_key == Some(key))
    }

    /// The children of `parent`, archived ones included, in the order of [`sibling_order`]: the
    /// order of the list page at every level.
    pub(crate) fn ordered_children(&self, parent: AccountId) -> Vec<&Account> {
        self.ordered_in(Some(parent))
    }

    /// Everything below `root`, archived accounts included, as the list page writes it out: each
    /// account followed by what is inside it, in [`Tree::ordered_children`]'s order, with its
    /// level (1 directly under `root`). A corrupt chain deeper than [`MAX_DEPTH`] stops there.
    pub(crate) fn walk(&self, root: AccountId) -> Vec<(&Account, u8)> {
        let mut out = Vec::new();
        self.walk_into(root, 1, &mut out);
        out
    }

    /// The step of [`Tree::walk`] at `level`.
    fn walk_into<'a>(&'a self, parent: AccountId, level: u8, out: &mut Vec<(&'a Account, u8)>) {
        if usize::from(level) >= MAX_DEPTH.saturating_add(1) {
            return;
        }
        for child in self.ordered_children(parent) {
            out.push((child, level));
            self.walk_into(child.id, level.saturating_add(1), out);
        }
    }

    /// The full name of `id`, each part with its person ([`crate::full_name::written`]), or an empty
    /// text for an unknown id or a broken chain, which the operations never produce and `check`
    /// reports.
    pub(crate) fn full(&self, id: AccountId) -> String {
        full_name::written(self, id).unwrap_or_default()
    }

    /// What a refusal of `action` on `account` needs of it (decision 136): its word and its own
    /// name.
    pub(crate) fn refused(&self, account: &Account, action: Action) -> Refused {
        Refused {
            word: Word::of(account.kind),
            name: Some(account.name.clone()),
            action,
        }
    }

    /// The name of the section of `kind` as stored, found by its key; the kind's name at setup
    /// when the root is missing, which `check` reports.
    pub(crate) fn section_name(&self, kind: Kind) -> String {
        self.root_of(kind)
            .map_or_else(|| kind.root_name().to_owned(), |root| root.name.clone())
    }

    /// The ids from `id` up to its root, `id` first; `None` for an unknown id, a broken chain
    /// or a chain of more than [`MAX_DEPTH`] steps (a cycle), which the operations never
    /// produce and `check` reports.
    pub(crate) fn chain(&self, id: AccountId) -> Option<Vec<AccountId>> {
        let mut chain = Vec::new();
        let mut cursor = id;
        loop {
            let account = self.by_id.get(&cursor)?;
            chain.push(cursor);
            match account.parent_id {
                None => return Some(chain),
                Some(_) if chain.len() > MAX_DEPTH => return None,
                Some(parent) => cursor = parent,
            }
        }
    }

    /// The children of `parent`, archived ones included.
    fn children_of(&self, parent: AccountId) -> impl Iterator<Item = &Account> {
        self.by_id
            .values()
            .filter(move |account| account.parent_id == Some(parent))
    }

    /// The accounts in the place `parent` (`None` for the roots), archived ones included, in the
    /// order of [`sibling_order`].
    pub(crate) fn ordered_in(&self, parent: Option<AccountId>) -> Vec<&Account> {
        let mut found: Vec<&Account> = self
            .by_id
            .values()
            .filter(|account| account.parent_id == parent)
            .collect();
        found.sort_by_cached_key(|account| sibling_order(account, &self.owners));
        found
    }
}

/// What accounts in one place are ordered by, wherever they are listed (SPEC decision 288): the
/// fold of the name (decision 95); among names that fold alike joint first, then the people in the
/// order `owners` gives; then the number.
pub(crate) fn sibling_order(account: &Account, owners: &OwnerOrder) -> (String, usize, AccountId) {
    (
        fold::fold(&account.name),
        owners.place(account.owner_user_id),
        account.id,
    )
}

/// The columns of a new row that the two creators write.
struct NewRow<'a> {
    name: &'a str,
    parent: Option<AccountId>,
    kind: Kind,
    system_key: Option<SystemKey>,
    owner: Option<UserId>,
}

/// Inserts `row` by `by` at `now`, the updated pair equal to the created pair, the balance-only
/// flag off, and returns it as stored.
async fn insert_row(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    row: NewRow<'_>,
) -> Result<Account, AccountError> {
    let folded = fold::fold(row.name);
    let id = sqlx::query!(
        "INSERT INTO accounts (name, name_folded, parent_id, kind, system_key, owner_user_id, is_balance_only, archived_at, created_by, created_at, updated_by, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, NULL, ?7, ?8, ?7, ?8)",
        row.name,
        folded,
        row.parent,
        row.kind,
        row.system_key,
        row.owner,
        by,
        now
    )
    .execute(&mut **tx)
    .await?
    .last_insert_rowid();
    reload(tx, AccountId(id)).await
}

/// Writes a system account (SPEC 6.2) for setup: `key`'s name and kind, under `parent` (`None`
/// for a root), by `by` at `now`. Only setup calls this; no later operation writes a key.
pub(crate) async fn insert_system_account(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    key: SystemKey,
    parent: Option<AccountId>,
) -> Result<Account, AccountError> {
    insert_row(
        tx,
        by,
        now,
        NewRow {
            name: key.name(),
            parent,
            kind: key.kind(),
            system_key: Some(key),
            owner: None,
        },
    )
    .await
}

/// Writes a starter-chart account (SPEC 6.2) for setup: `name` under `parent` with `kind`, no
/// key and no owner, by `by` at `now`. The names come from `setup::STARTER_CHART` and satisfy
/// the name, depth and sibling rules by construction; only setup calls this.
pub(crate) async fn insert_starter_account(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    name: &str,
    parent: AccountId,
    kind: Kind,
) -> Result<Account, AccountError> {
    insert_row(
        tx,
        by,
        now,
        NewRow {
            name,
            parent: Some(parent),
            kind,
            system_key: None,
            owner: None,
        },
    )
    .await
}

/// The account `id` as stored after a write, which must exist.
async fn reload(tx: &mut WriteTransaction, id: AccountId) -> Result<Account, AccountError> {
    account(tx, id).await?.ok_or(AccountError::NoSuchAccount)
}

use crate::book::{self, BookError};
use crate::money::{MinorDigits, Money};
use crate::users::{OwnerOrder, User};
use crate::{balances, full_name, users};

/// What is saved in the boxes of the change form (decision 134): the name, the account it sits
/// inside and its owner (`None` for joint). A fresh change form shows these and sends them back
/// as what it showed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountBoxes {
    pub name: String,
    pub parent: Option<AccountId>,
    pub owner: Option<UserId>,
}

/// One box of the change form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxName {
    Name,
    Inside,
    Owner,
}

impl BoxName {
    /// How the clash's sentence names the box: `its name`, `its place`, `its owner`.
    pub const fn as_str(self) -> &'static str {
        match self {
            BoxName::Name => "its name",
            BoxName::Inside => "its place",
            BoxName::Owner => "its owner",
        }
    }
}

/// Another save changed a box that this one changes to another value, after the form was
/// opened (decision 134, the pause's P2): nothing of this save is written. The clash page shows
/// what is saved in the clashing boxes, sends what is saved now in every box as what it showed,
/// and holds what the person typed in the boxes they changed and what is saved now in every
/// other box, so that Save mine writes only the person's own boxes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clash {
    /// The account's full place as saved now.
    pub place: String,
    /// The boxes this save changes that another save changed meanwhile to another value, in
    /// the form's order.
    pub boxes: Vec<BoxName>,
    /// The boxes the person changed from what the form showed, clashing or not, in the form's
    /// order: the clash page keeps what was typed in these and what is saved in the others.
    pub changed: Vec<BoxName>,
    /// What is saved now in every box.
    pub saved: AccountBoxes,
}

impl Clash {
    /// The line at the top of the clash page, naming what was changed meanwhile in the order
    /// name, place, owner: `Its name and its place were changed while you were working.`
    pub fn line(&self) -> String {
        let names: Vec<&str> = self.boxes.iter().map(|name| name.as_str()).collect();
        let (list, verb) = match names.as_slice() {
            [one] => ((*one).to_owned(), "was"),
            [first @ .., last] => (format!("{} and {last}", first.join(", ")), "were"),
            [] => (String::from("it"), "was"),
        };
        let mut characters = list.chars();
        let list: String = characters
            .next()
            .map(|first| first.to_uppercase().chain(characters).collect())
            .unwrap_or_default();
        format!("{list} {verb} changed while you were working.")
    }

    /// What was not done (`Not saved.`) and the line.
    pub fn two_parts(&self) -> TwoParts {
        TwoParts::new(NotDone::Saved, self.line())
    }
}

impl fmt::Display for Clash {
    /// What was not done and the line, one space apart: `Not saved. Its name was changed while
    /// you were working.`
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.two_parts())
    }
}

/// What a change made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Changed {
    /// The form sent what it showed: nothing was written.
    Nothing,
    /// The changed boxes were saved; the account as stored now.
    Saved(Account),
}

/// Why a change was not saved.
#[derive(Debug)]
pub enum ChangeError {
    /// Another save changed the same box to another value meanwhile (decision 134): 409.
    Clash(Box<Clash>),
    /// Every refusal of the form at once (decision 136, the pause's P3): 422.
    Refused(Box<FormRefusals>),
    /// Not a refusal: `NoSuchAccount` (the page for an unknown address), a missing built-in
    /// account or a database failure (decision 102).
    Failed(AccountError),
}

impl fmt::Display for ChangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Clash(clash) => write!(f, "{clash}"),
            Self::Refused(refusals) => write!(f, "{refusals}"),
            Self::Failed(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ChangeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Clash(_) | Self::Refused(_) => None,
            Self::Failed(error) => Some(error),
        }
    }
}

/// Changes `account` from the change form (decision 134, the pause's P2, P3 and P4), by `by`
/// at `now`, in `tx`, judging in this order and writing nothing before both are settled
/// (decision 99):
///
/// - **Changed** is judged per box against what the form `shown`: the name after it is
///   normalized as the core stores it (a trailing space is no change; a change of capitals
///   alone is one); a box `wanted` does not carry (`Sent::Absent`) is unchanged; a shown value
///   that is absent or malformed equals nothing saved, so that box counts as changed by
///   another save.
/// - **First the clash**: a box the person changed, that another save changed since the form
///   was shown, to a value other than this save's, is a [`Clash`] naming those boxes, and
///   nothing is written. Two saves that changed a box to the same value do not clash, and that
///   box needs no write.
/// - **Then every refusal at once**, as [`FormRefusals`] (P3), each what was not done (`Not
///   saved.`) and its line: the name rules and the name taken where the save ends, by the name,
///   the place and the owner it would leave together (SPEC decision 288), judged whenever it
///   changes any of the three and nothing else is refused, in a box or at the top, so a rename and
///   a move in one save pass when the owner has no such name in the new place; the line stands
///   under Name, or under Owner when the owner is the one box the save changes;
///   the place judged by the same function as the change form's pick list
///   ([`crate::chart::edit_form`]): a number no account has, a malformed one or a built-in
///   account `PlaceNotListed`, another section `KindMismatch`, an archived place
///   `ParentArchived`, the account itself or a place inside it `MoveUnderDescendant`, too deep
///   `TooDeep`; the owner: a number no user has, a malformed one or a deactivated user who is
///   not the saved owner `OwnerNotListed`; an owner sent for a category, an account under
///   Equity or a built-in account `OwnerNotAllowed` at the top, since that form has no Owner
///   box. A section is `Section`. An archived account takes a
///   new name alone: a change of its place or its owner from what the form showed is
///   `ArchivedMeanwhile` at the top (P4), and nothing is written. A name left as it is stored is
///   not judged again (SPEC decision 272): only a name the save changes meets the name rules, so
///   a name stored before the angle and the middle dot were refused keeps its sign through a save
///   that moves the account or changes its owner.
/// - **Then the write**, in one statement, so that a save that ends allowed never meets a unique
///   index for a state it only passes through (SPEC decision 288): the changed boxes, every other
///   as it is saved, with the updated pair (INV-26); a form that
///   changes nothing, or only boxes already saved as sent, writes nothing (`Changed::Nothing`).
///
/// An unknown account is `ChangeError::Failed(NoSuchAccount)`.
pub async fn change_account(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    account: AccountId,
    shown: &SentBoxes,
    wanted: &SentBoxes,
) -> Result<Changed, ChangeError> {
    let tree = Tree::load(tx).await.map_err(ChangeError::Failed)?;
    let current = tree
        .get(account)
        .ok_or(ChangeError::Failed(AccountError::NoSuchAccount))?;
    let place = tree.full(account);
    let saved = AccountBoxes {
        name: current.name.clone(),
        parent: current.parent_id,
        owner: current.owner_user_id,
    };
    let shown_name = match &shown.name {
        Sent::Value(name) => Some(fold::normalize(name)),
        Sent::Absent | Sent::Malformed => None,
    };
    let wanted_name = match &wanted.name {
        Sent::Absent => Wanted::Unsent,
        Sent::Value(name) => Wanted::Value(fold::normalize(name)),
        Sent::Malformed => Wanted::Malformed,
    };
    let name_box = judge(shown_name.as_ref(), &wanted_name, &saved.name);
    let shown_inside = match shown.inside {
        Sent::Value(id) => Some(Some(id)),
        Sent::Absent | Sent::Malformed => None,
    };
    let wanted_inside = match wanted.inside {
        Sent::Absent => Wanted::Unsent,
        Sent::Value(id) => Wanted::Value(Some(id)),
        Sent::Malformed => Wanted::Malformed,
    };
    let inside_box = judge(shown_inside.as_ref(), &wanted_inside, &saved.parent);
    let shown_owner = match shown.owner {
        Sent::Value(owner) => Some(owner),
        Sent::Absent | Sent::Malformed => None,
    };
    let wanted_owner = match wanted.owner {
        Sent::Absent => Wanted::Unsent,
        Sent::Value(owner) => Wanted::Value(owner),
        Sent::Malformed => Wanted::Malformed,
    };
    let owner_box = judge(shown_owner.as_ref(), &wanted_owner, &saved.owner);
    let boxes = [
        (BoxName::Name, name_box),
        (BoxName::Inside, inside_box),
        (BoxName::Owner, owner_box),
    ];
    let clashing: Vec<BoxName> = boxes
        .iter()
        .filter(|(_, judged)| judged.clash)
        .map(|(name, _)| *name)
        .collect();
    if !clashing.is_empty() {
        return Err(ChangeError::Clash(Box::new(Clash {
            place,
            boxes: clashing,
            changed: boxes
                .iter()
                .filter(|(_, judged)| judged.changed)
                .map(|(name, _)| *name)
                .collect(),
            saved,
        })));
    }
    let refused = |action| tree.refused(current, action);
    let mut refusals = FormRefusals::default();
    if current.is_root() && (name_box.write || inside_box.write || owner_box.write) {
        refusals.top = Some(AccountError::Section {
            refused: refused(Action::Changed),
        });
        return Err(ChangeError::Refused(Box::new(refusals)));
    }
    let people = tree.people();
    let archived = current.is_archived();
    if archived && (inside_box.write || owner_box.write) {
        refusals.top = Some(AccountError::ArchivedMeanwhile { kind: current.kind });
    }
    let mut new_name = None;
    if name_box.write {
        let typed = match &wanted.name {
            Sent::Value(name) => name.as_str(),
            Sent::Absent | Sent::Malformed => "",
        };
        match fold::checked_name(typed) {
            Ok(name) => new_name = Some(name),
            Err(error) => {
                refusals.name = Some(AccountError::Name {
                    refused: refused(Action::Renamed),
                    error,
                });
            }
        }
    }
    let mut new_parent = None;
    if inside_box.write && !archived {
        let moved = refused(Action::Moved);
        let refusal = if current.is_system() {
            Some(AccountError::BuiltIn { refused: moved })
        } else {
            match wanted.inside {
                Sent::Value(target) => {
                    let refusal = move_place_refusal(&tree, people, current, target, &moved);
                    if refusal.is_none() {
                        new_parent = Some(target);
                    }
                    refusal
                }
                Sent::Absent | Sent::Malformed => {
                    Some(AccountError::PlaceNotListed { refused: moved })
                }
            }
        };
        refusals.inside = refusal;
    }
    let mut new_owner = None;
    if owner_box.write && !archived {
        let changed = refused(Action::Changed);
        if !current.may_have_owner() {
            // No page's form has an Owner box here: the form's top, never a box (words.md
            // section 10), so the count never counts a box the form does not have.
            refusals.top = Some(AccountError::OwnerNotAllowed { refused: changed });
        } else {
            match wanted.owner {
                Sent::Value(None) => new_owner = Some(None),
                Sent::Value(Some(user)) => {
                    if owner_offered(people, user, saved.owner) {
                        new_owner = Some(Some(user));
                    } else {
                        refusals.owner = Some(AccountError::OwnerNotListed { refused: changed });
                    }
                }
                Sent::Absent | Sent::Malformed => {
                    refusals.owner = Some(AccountError::OwnerNotListed { refused: changed });
                }
            }
        }
    }
    let changes = new_name.is_some() || new_parent.is_some() || new_owner.is_some();
    if changes && refusals.is_empty() {
        let typed = match (&new_name, &wanted.name) {
            (Some(_), Sent::Value(typed)) => typed.as_str(),
            _ => saved.name.as_str(),
        };
        let ends = Ends {
            name: new_name.as_deref().unwrap_or(&saved.name),
            typed,
            parent: new_parent.or(saved.parent),
            owner: new_owner.unwrap_or(saved.owner),
            account: Some(account),
        };
        let has_owner_box = current.may_have_owner() && !archived;
        let (action, offers) = match (new_name.is_some(), new_parent.is_some()) {
            (false, false) => (Action::Changed, Offers::OwnerOrName),
            (true, false) if has_owner_box => (Action::Renamed, Offers::NameOrOwner),
            (true, false) => (Action::Renamed, Offers::Name),
            (renamed, true) => (
                if renamed {
                    Action::Renamed
                } else {
                    Action::Moved
                },
                if has_owner_box {
                    Offers::NamePlaceOrOwner
                } else {
                    Offers::NameOrPlace
                },
            ),
        };
        let taken = name_taken(&tree, &ends, &refused(action), offers);
        if offers == Offers::OwnerOrName {
            refusals.owner = taken;
        } else {
            refusals.name = taken;
        }
    }
    if !refusals.is_empty() {
        return Err(ChangeError::Refused(Box::new(refusals)));
    }
    if !changes {
        return Ok(Changed::Nothing);
    }
    let boxes = AccountBoxes {
        name: new_name.unwrap_or(saved.name),
        parent: new_parent.or(saved.parent),
        owner: new_owner.unwrap_or(saved.owner),
    };
    let write = async {
        write_boxes(tx, by, now, account, &boxes).await?;
        reload(tx, account).await
    };
    write.await.map(Changed::Saved).map_err(ChangeError::Failed)
}

/// What a request sends in one box of the change form, after it was parsed and normalized.
enum Wanted<T> {
    /// The request does not carry the box: unchanged.
    Unsent,
    Value(T),
    /// Not a well-formed number: changed, and refused under its box.
    Malformed,
}

/// How one box of a change was judged (decision 134, the pause's P2).
#[derive(Clone, Copy)]
struct Judged {
    /// The person changed the box from what the form showed.
    changed: bool,
    /// Another save changed it since the form was shown, to another value than this save's.
    clash: bool,
    /// The box needs a write: changed, to another value than what is saved.
    write: bool,
}

/// Judges one box: `shown` is what the form showed (`None` for a missing or malformed shown
/// value, which equals nothing saved), `wanted` what the request sends, `saved` what is saved.
fn judge<T: PartialEq>(shown: Option<&T>, wanted: &Wanted<T>, saved: &T) -> Judged {
    let other_changed = shown != Some(saved);
    match wanted {
        Wanted::Unsent => Judged {
            changed: false,
            clash: false,
            write: false,
        },
        Wanted::Value(value) => {
            let changed = shown != Some(value);
            let differs = value != saved;
            Judged {
                changed,
                clash: changed && other_changed && differs,
                write: changed && differs,
            }
        }
        Wanted::Malformed => Judged {
            changed: true,
            clash: other_changed,
            write: true,
        },
    }
}

/// Whether `typed` and `in_use`, a name already in use that the fold finds equal to it, differ by
/// capitals or spaces alone (words.md section 4, the pause's ruling on finding C23): true when
/// the two are not letter for letter the same and become the same once capitals and extra spaces
/// are set aside; false when they are the same, or are equal only by another folding (a
/// full-width letter, an accent typed as two signs, a ligature). The name taken's line says
/// Capitals and extra spaces do not count. only when this is true. Every place that sets
/// `AccountError::NameTaken`'s `capitals` calls it.
pub fn capitals_or_spaces_differ(typed: &str, in_use: &str) -> bool {
    typed != in_use
        && fold::normalize(typed).to_lowercase() == fold::normalize(in_use).to_lowercase()
}

/// Writes `name` (normalized, checked) as the name of `account` with its fold and the updated
/// pair of `by` at `now`.
async fn write_name(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    account: AccountId,
    name: &str,
) -> Result<(), AccountError> {
    let folded = fold::fold(name);
    sqlx::query!(
        "UPDATE accounts SET name = ?1, name_folded = ?2, updated_by = ?3, updated_at = ?4 WHERE id = ?5",
        name,
        folded,
        by,
        now,
        account
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Writes `boxes`, the name (normalized, checked) with its fold, the parent and the owner, as those
/// of `account`, with the updated pair of `by` at `now`, in one statement, so that a save judged
/// where it ends never meets a unique index halfway.
async fn write_boxes(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    account: AccountId,
    boxes: &AccountBoxes,
) -> Result<(), AccountError> {
    let folded = fold::fold(&boxes.name);
    sqlx::query!(
        "UPDATE accounts SET name = ?1, name_folded = ?2, parent_id = ?3, owner_user_id = ?4, updated_by = ?5, updated_at = ?6 WHERE id = ?7",
        boxes.name,
        folded,
        boxes.parent,
        boxes.owner,
        by,
        now,
        account
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Writes `parent` as the parent of `account` with the updated pair of `by` at `now`.
async fn write_parent(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    account: AccountId,
    parent: AccountId,
) -> Result<(), AccountError> {
    sqlx::query!(
        "UPDATE accounts SET parent_id = ?1, updated_by = ?2, updated_at = ?3 WHERE id = ?4",
        parent,
        by,
        now,
        account
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Writes `owner` (`None` for joint) as the owner of `account` with the updated pair of `by`
/// at `now`.
async fn write_owner(
    tx: &mut WriteTransaction,
    by: UserId,
    now: Timestamp,
    account: AccountId,
    owner: Option<UserId>,
) -> Result<(), AccountError> {
    sqlx::query!(
        "UPDATE accounts SET owner_user_id = ?1, updated_by = ?2, updated_at = ?3 WHERE id = ?4",
        owner,
        by,
        now,
        account
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The book's minor digits, with which a refusal writes an amount (SPEC 6.10); a missing or
/// unreadable book row is a failure, not a refusal.
async fn book_digits(conn: &mut sqlx::SqliteConnection) -> Result<MinorDigits, AccountError> {
    match book::book(conn).await {
        Ok(Some(book)) => Ok(book.minor_digits),
        Ok(None) => Err(AccountError::Database(sqlx::Error::RowNotFound)),
        Err(BookError::Database(error)) => Err(AccountError::Database(error)),
        Err(error) => Err(AccountError::Database(sqlx::Error::Protocol(
            error.to_string(),
        ))),
    }
}

impl Tree {
    /// The account `id`, if any.
    pub(crate) fn get(&self, id: AccountId) -> Option<&Account> {
        self.by_id.get(&id)
    }

    /// The depth of `id`: 1 for a root.
    pub(crate) fn depth(&self, id: AccountId) -> Option<usize> {
        self.chain(id).map(|chain| chain.len())
    }

    /// Whether `id` is `of` or lies below it.
    pub(crate) fn is_descendant(&self, id: AccountId, of: AccountId) -> bool {
        self.chain(id).is_some_and(|chain| chain.contains(&of))
    }

    /// The height of the subtree at `id`: 1 for a leaf, 1 more than the tallest child's.
    fn height(&self, id: AccountId) -> usize {
        self.children_of(id)
            .map(|child| self.height(child.id))
            .max()
            .map_or(1, |tallest| tallest.saturating_add(1))
    }

    /// The account in the place `parent` (`None` for the roots), other than `except`, that keeps
    /// `owner` from having one whose name has the fold `folded` there (SPEC decision 288): the one
    /// of that very owner, archived or not, "no owner" being one owner, so that joint accounts,
    /// categories and the accounts under Equity keep one name in one place. An owner, the one asked
    /// for and the one stored alike, is read only where the account may have one (its kind allows
    /// one, [`Kind::allows_owner`], and it is not built in); any other account counts as having
    /// none, whatever owner a damaged book stores for it, as in INV-10 of `nage check`.
    fn name_in_use(
        &self,
        parent: Option<AccountId>,
        folded: &str,
        owner: Option<UserId>,
        except: Option<AccountId>,
    ) -> Option<&Account> {
        let may_have_owner = match except.and_then(|id| self.get(id)) {
            Some(account) => account.may_have_owner(),
            None => parent
                .and_then(|parent| self.get(parent))
                .is_some_and(|parent| parent.kind.allows_owner()),
        };
        let owner = owner.filter(|_| may_have_owner);
        self.by_id.values().find(|account| {
            account.parent_id == parent
                && Some(account.id) != except
                && account.owner_user_id.filter(|_| account.may_have_owner()) == owner
                && fold::fold(&account.name) == folded
        })
    }
}

/// An owner is allowed on an account of `kind` only when the kind allows one (Assets and
/// Liabilities: `OwnerNotAllowed`) and the user exists (`OwnerNotListed`); a deactivated user
/// may own (decision 96: ownership is a label). `refused` is the refusal's first part.
async fn check_owner(
    tx: &mut WriteTransaction,
    kind: Kind,
    owner: UserId,
    refused: &Refused,
) -> Result<(), AccountError> {
    if !kind.allows_owner() {
        return Err(AccountError::OwnerNotAllowed {
            refused: refused.clone(),
        });
    }
    if users::user(tx, owner).await?.is_none() {
        return Err(AccountError::OwnerNotListed {
            refused: refused.clone(),
        });
    }
    Ok(())
}
