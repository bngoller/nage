//! An account's full name, and finding an account by it (SPEC 6.2, decisions 263 and 289): the
//! parts from the section down, joined by colons, for the terminal, the log and an error, never
//! for a page, which writes a place ([`crate::chart::write_place`]). Two people may each have an
//! account of one name in one place, so a part that has an owner carries that person after a
//! middle dot, by the username, which is the one name no two people share:
//! `Assets:Wallet · alex:Coins · alex`. Every part that has an owner carries it, whatever the part
//! before it, and a part without one stands bare, so that a line is exact by itself. Read back, a
//! part may also say Joint for the account under Assets or Liabilities without an owner, and a part
//! that more than one account answers to is refused ([`AccountError::NameShared`]): the first match
//! never wins.

use unicode_normalization::UnicodeNormalization as _;

use crate::accounts::{Account, AccountError, AccountId, Tree};
use crate::chart::{JOINT, PERSON};
use crate::fold::{MIDDLE_DOT, fold, normalize};
use crate::users::UserId;

/// What stands between two parts of a full name.
const BETWEEN: &str = ":";

/// Whose a part of a full name is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Person<'a> {
    pub(crate) id: UserId,
    /// `None` where a damaged book has lost the user's row.
    pub(crate) username: Option<&'a str>,
}

/// One part of a full name: `name`, followed where the account has an owner by a middle dot with a
/// space on each side and the owner's username (`Chequing · sam`), or `user 7`, the number, where
/// the username is not known.
pub(crate) fn part(name: &str, owner: Option<Person<'_>>) -> String {
    match owner {
        None => name.to_owned(),
        Some(Person {
            username: Some(username),
            ..
        }) => format!("{name}{PERSON}{username}"),
        Some(Person { id, username: None }) => format!("{name}{PERSON}user {id}"),
    }
}

/// The full name that `parts` make, each as [`part`] writes it, the section first.
pub(crate) fn join(parts: &[String]) -> String {
    parts.join(BETWEEN)
}

/// The full name of the account `id` in `tree`, each part with its person; `None` for an unknown
/// id or a broken chain, which the operations never produce and `nage check` reports.
pub(crate) fn written(tree: &Tree, id: AccountId) -> Option<String> {
    joined(tree, id, |account| own_part(tree, account))
}

/// The parts of the account `id` in `tree`, the section first, each as `write` writes it, joined;
/// `None` for an unknown id or a broken chain.
fn joined(tree: &Tree, id: AccountId, write: impl Fn(&Account) -> String) -> Option<String> {
    let parts: Vec<String> = tree
        .chain(id)?
        .into_iter()
        .rev()
        .filter_map(|step| tree.get(step))
        .map(write)
        .collect();
    Some(join(&parts))
}

/// `account` as [`part`] writes it, its owner named by the people of `tree`.
fn own_part(tree: &Tree, account: &Account) -> String {
    let owner = account.owner_user_id.map(|id| Person {
        id,
        username: username(tree, id),
    });
    part(&account.name, owner)
}

/// The username of `owner`; `None` where a damaged book has lost the user's row.
fn username(tree: &Tree, owner: UserId) -> Option<&str> {
    tree.people()
        .iter()
        .find(|user| user.id == owner)
        .map(|user| user.username.as_str())
}

/// How the account `id` of `tree` is asked for: its full name, in which a joint part that shares its
/// name with another account of its place says Joint.
fn asked_for(tree: &Tree, id: AccountId) -> Option<String> {
    joined(tree, id, |account| {
        if is_joint(account) && shares_its_name(tree, account) {
            format!("{}{PERSON}{JOINT}", account.name)
        } else {
            own_part(tree, account)
        }
    })
}

/// Whether `account` is one that Joint after the dot asks for: under Assets or Liabilities, without
/// an owner.
fn is_joint(account: &Account) -> bool {
    account.may_have_owner() && account.owner_user_id.is_none()
}

/// Whether another account of the same place has the name of `account`, whoever owns it.
fn shares_its_name(tree: &Tree, account: &Account) -> bool {
    let folded = fold(&account.name);
    tree.ordered_in(account.parent_id)
        .into_iter()
        .any(|other| other.id != account.id && fold(&other.name) == folded)
}

/// The full name of the account `id`, each part with its person (`Assets:Chequing · sam`);
/// `NoSuchAccount` for an unknown id.
pub async fn of(conn: &mut sqlx::SqliteConnection, id: AccountId) -> Result<String, AccountError> {
    let tree = Tree::load(conn).await?;
    written(&tree, id).ok_or(AccountError::NoSuchAccount)
}

/// The account of `tree` whose full name is `full_name`, archived ones included. Each part, from
/// the section down, is matched by the fold among the accounts of its place, and is read every way
/// its middle dots allow (SPEC decision 289):
///
/// - as a whole name: every account of that name answers, whoever owns it, so a part without a
///   person finds its account while the place has only one of that name;
/// - for each middle dot in it, as a name with its person, the name before the dot and the person
///   after it, with or without the spaces around it: the account of that name whose owner's username
///   has that person's fold answers;
/// - where the word after the dot is `Joint`, in any capitals, the account of that name under Assets
///   or Liabilities without an owner answers too. A category or an account under Equity asked for
///   as Joint is not found.
///
/// One account answering, in however many ways, is found; none, or an empty part, is `Ok(None)`;
/// more than one is refused as `NameShared`, and the first match never wins. So two corners that
/// other rules leave open are refused rather than guessed:
///
/// - in a book where a person signs in as joint, `joint` after the dot answers to that person's
///   account and to the one without an owner alike: it finds either while the other is not there,
///   and is refused while both are;
/// - a name or a username stored with a middle dot, from before the name rule refused the sign (SPEC
///   decision 272), is still found, and is refused where the same words name another account too.
///
/// In a `NameShared`, `asked` is what was asked, each part normalized, down to the refused part, and
/// `candidates` how each account is asked for (its full name, a joint part that shares its name
/// saying Joint), joint first, then by person. Each candidate then finds its own account, but in
/// the two corners above: there nothing is promised of the candidates but that neither account is
/// found for the other.
pub(crate) fn resolve(tree: &Tree, full_name: &str) -> Result<Option<Account>, AccountError> {
    let mut found: Option<&Account> = None;
    let mut asked: Vec<String> = Vec::new();
    for typed in full_name.split(BETWEEN) {
        let typed = normalize(typed);
        if typed.is_empty() {
            return Ok(None);
        }
        let readings = Readings::of(&typed);
        asked.push(typed);
        let answering: Vec<&Account> = tree
            .ordered_in(found.map(|account| account.id))
            .into_iter()
            .filter(|account| readings.answered_by(tree, account))
            .collect();
        match answering.as_slice() {
            [] => return Ok(None),
            [one] => found = Some(*one),
            several => {
                return Err(AccountError::NameShared {
                    asked: join(&asked),
                    candidates: several
                        .iter()
                        .filter_map(|account| asked_for(tree, account.id))
                        .collect(),
                });
            }
        }
    }
    Ok(found.cloned())
}

/// Every way one part of a full name is read ([`resolve`]), each text by its fold.
struct Readings {
    /// The part as a whole name.
    whole: String,
    /// For each middle dot in it, the name before the dot and the person after it.
    with_person: Vec<(String, String)>,
}

impl Readings {
    /// The readings of `typed`, a part as asked. The part is cut at its dots before either half is
    /// folded, since a letter's small form can depend on what follows it in the word (the Greek
    /// sigma), and after its compatible form is taken, in which every sign that the fold reads as the
    /// dot is one.
    fn of(typed: &str) -> Self {
        let compatible: String = typed.nfkc().collect();
        Self {
            whole: fold(typed),
            with_person: compatible
                .match_indices(MIDDLE_DOT)
                .filter_map(|(at, _)| {
                    let (name, rest) = compatible.split_at(at);
                    let person = rest.strip_prefix(MIDDLE_DOT)?;
                    Some((fold(name), fold(person)))
                })
                .collect(),
        }
    }

    /// Whether `account` of `tree` answers to one of the readings.
    fn answered_by(&self, tree: &Tree, account: &Account) -> bool {
        let folded = fold(&account.name);
        if folded == self.whole {
            return true;
        }
        let owner = account
            .owner_user_id
            .and_then(|owner| username(tree, owner))
            .map(fold);
        self.with_person.iter().any(|(name, person)| {
            *name == folded
                && (owner.as_ref() == Some(person) || (is_joint(account) && *person == fold(JOINT)))
        })
    }
}
