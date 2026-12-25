//! The history of every entry (SPEC decisions 218, 243, 261, 283 and 284, INV-29): one line for
//! each version of a transaction, with who set it, when, how it came about and the whole entry as
//! it then stood. The three writes of [`crate::transactions`] record their line here, in their own
//! write transaction; migration 0003 writes the first line of an entry older than the history. The
//! document is written by SQLite from the stored rows, by one SELECT that the migration and
//! [`record`] share, and read back here into the core's own types: a line that cannot be read is a
//! refusal naming the entry and the version, never a guess. Nothing in the core changes or deletes
//! a line.

use std::fmt;
use std::marker::PhantomData;
use std::str::FromStr;

use serde::de::value::MapAccessDeserializer;
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};

use crate::accounts::AccountId;
use crate::date::Date;
use crate::money::Money;
use crate::storage::WriteTransaction;
use crate::timestamp::Timestamp;
use crate::transactions::{Origin, Posting, PostingId, Transaction, TransactionId};
use crate::users::UserId;

/// The layout of the documents this version writes and the only one it reads.
pub const LAYOUT: i64 = 1;

/// How a version of an entry came about, stored as a short key. The schema keeps the keys' form
/// and no list, since later slices add to them (decision 243).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum How {
    /// The entry was made, whatever its origin.
    Created,
    /// The entry was changed.
    Edited,
    /// The entry was removed (the soft delete, which keeps it stored).
    Removed,
    /// The entry was in the book before the history was: its first line, written by the update.
    AtUpdate,
}

impl How {
    /// The four keys' values, in the order above.
    pub const ALL: [How; 4] = [How::Created, How::Edited, How::Removed, How::AtUpdate];

    /// The stored key: `created`, `edited`, `removed`, `at_update`.
    pub const fn as_str(self) -> &'static str {
        match self {
            How::Created => "created",
            How::Edited => "edited",
            How::Removed => "removed",
            How::AtUpdate => "at_update",
        }
    }
}

impl fmt::Display for How {
    /// The stored key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for How {
    type Err = UnknownHow;

    /// Exactly one of the four stored keys.
    fn from_str(text: &str) -> Result<How, UnknownHow> {
        How::ALL
            .into_iter()
            .find(|how| how.as_str() == text)
            .ok_or_else(|| UnknownHow(text.to_owned()))
    }
}

/// A text that is not one of the four keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownHow(pub String);

impl fmt::Display for UnknownHow {
    /// `unknown kind of change "<text>"`, the text quoted as Rust quotes it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown kind of change {:?}", self.0)
    }
}

impl std::error::Error for UnknownHow {}

/// One line of the history: a version of an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The entry's number. The entry itself may be gone: the history has no foreign key to it.
    pub transaction: TransactionId,
    pub version: i64,
    pub how: How,
    pub changed_by: UserId,
    pub changed_at: Timestamp,
    pub document: Document,
}

/// The entry as it stood at a line's version: every field of a document of layout 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    pub id: TransactionId,
    pub date: Date,
    pub payee: String,
    pub memo: String,
    pub origin: Origin,
    pub version: i64,
    pub created_by: UserId,
    pub created_at: Timestamp,
    pub updated_by: UserId,
    pub updated_at: Timestamp,
    pub deleted_by: Option<UserId>,
    pub deleted_at: Option<Timestamp>,
    /// The postings by id.
    pub postings: Vec<DocumentPosting>,
}

impl Document {
    /// The entry as [`crate::transactions::transaction`] returned it at that version, for
    /// comparison: the same fields, without what a [`Transaction`] does not hold (the accounts'
    /// places and the import columns).
    pub fn transaction(&self) -> Transaction {
        Transaction {
            id: self.id,
            date: self.date,
            payee: self.payee.clone(),
            memo: self.memo.clone(),
            origin: self.origin,
            version: self.version,
            created_by: self.created_by,
            created_at: self.created_at,
            updated_by: self.updated_by,
            updated_at: self.updated_at,
            deleted_by: self.deleted_by,
            deleted_at: self.deleted_at,
            postings: self
                .postings
                .iter()
                .map(|posting| Posting {
                    id: posting.id,
                    account: posting.account,
                    amount: posting.amount,
                })
                .collect(),
        }
    }
}

/// One part of an account's place as it was at a line's moment (decision 283).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacePart {
    /// The part's name at that moment, whatever it is called today.
    pub name: String,
    /// Whose the part was at that moment; `None` for a part that was joint or had no owner.
    pub owner: Option<UserId>,
}

/// A posting of a [`Document`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentPosting {
    pub id: PostingId,
    pub account: AccountId,
    /// The account's place from its root down, as it was at that moment; `None` for a side whose
    /// account was missing or cut off from its root, which only a damaged book holds.
    pub account_place: Option<Vec<PlacePart>>,
    /// In stored sign (SPEC 6.3).
    pub amount: Money,
    pub bank_date: Option<Date>,
    /// The number of the import's row, `import_rows.id`.
    pub import_row_id: Option<i64>,
    /// The text as stored.
    pub fingerprint: Option<String>,
    pub expects_mirror: bool,
}

/// Why the history could not be read.
#[derive(Debug)]
pub enum ChangeLogError {
    /// The line of `transaction` at `version` is stored and cannot be read: `why` says what is
    /// wrong with it.
    Unreadable {
        transaction: TransactionId,
        version: i64,
        why: Unreadable,
    },
    /// Any other database failure.
    Database(sqlx::Error),
}

impl fmt::Display for ChangeLogError {
    /// `the history line of transaction <number> for version <version> cannot be read: <why>`, or
    /// `database error: <error>`. No page and no command shows it in this slice.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable {
                transaction,
                version,
                why,
            } => write!(
                f,
                "the history line of transaction {transaction} for version {version} cannot be read: {why}"
            ),
            Self::Database(error) => write!(f, "database error: {error}"),
        }
    }
}

impl std::error::Error for ChangeLogError {
    /// The database's own error, or `None` for a line that cannot be read.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Unreadable { .. } => None,
            Self::Database(error) => Some(error),
        }
    }
}

impl From<sqlx::Error> for ChangeLogError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

/// What is wrong with a stored line. The line's own columns are read as stored and turned into
/// their types here, so that a damaged column is a refusal like a damaged document and never a
/// decode error of the database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// The line has no document: `it is empty`.
    NoDocument,
    /// The line's `how` is none of the four keys: the [`UnknownHow`]'s own words, `unknown kind of
    /// change "merged"`.
    UnknownHow(UnknownHow),
    /// The document's `layout` is not [`LAYOUT`]: `its layout is 2, not 1`. Decided before any
    /// other field is read, so a later layout is named as such whatever else it holds.
    Layout { found: i64 },
    /// The document is not an object of layout 1: a field is missing, unknown or of another type;
    /// `reason` is serde_json's own words: `its document does not read: <reason>`.
    Shape { reason: String },
    /// The document names another entry or version than its line; `transaction` and `version` are
    /// the document's: `its document is of transaction 7 at version 1`.
    OtherVersion {
        transaction: TransactionId,
        version: i64,
    },
    /// The document has a remover without a time or a time without a remover: `its document has
    /// one of deleted_by and deleted_at without the other`.
    HalfRemoved,
    /// The value of `field` (a column of the line or a field of its document) is outside its
    /// type's range, such as a day that is no date, an instant, an unknown origin or a yes or no
    /// that is neither 0 nor 1: `changed_at is "2019-12-31T23:59:59Z"`.
    Value { field: &'static str, value: String },
}

impl fmt::Display for Unreadable {
    /// The words each kind above quotes, its own values in the place of the example's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDocument => f.write_str("it is empty"),
            Self::UnknownHow(unknown) => write!(f, "{unknown}"),
            Self::Layout { found } => write!(f, "its layout is {found}, not {LAYOUT}"),
            Self::Shape { reason } => write!(f, "its document does not read: {reason}"),
            Self::OtherVersion {
                transaction,
                version,
            } => write!(
                f,
                "its document is of transaction {transaction} at version {version}"
            ),
            Self::HalfRemoved => {
                f.write_str("its document has one of deleted_by and deleted_at without the other")
            }
            Self::Value { field, value } => write!(f, "{field} is {value:?}"),
        }
    }
}

/// A row of `change_log` as stored: no column has the core's type yet, and the document is bytes,
/// since SQLite keeps a text without asking whether it is one.
struct StoredLine {
    transaction_id: i64,
    version: i64,
    how: String,
    changed_by: i64,
    changed_at: String,
    document: Option<Vec<u8>>,
}

impl StoredLine {
    /// The line in the core's own types, or the refusal that names it.
    fn read(self) -> Result<Line, ChangeLogError> {
        let transaction = TransactionId(self.transaction_id);
        let version = self.version;
        self.typed().map_err(|why| ChangeLogError::Unreadable {
            transaction,
            version,
            why,
        })
    }

    /// The line's own columns, then its document, which must be the line's.
    fn typed(self) -> Result<Line, Unreadable> {
        let how = self.how.parse().map_err(Unreadable::UnknownHow)?;
        let changed_at = value("changed_at", &self.changed_at)?;
        let document = self.document.ok_or(Unreadable::NoDocument)?;
        let stored = StoredDocument::parse(&document)?;
        if (stored.id, stored.version) != (self.transaction_id, self.version) {
            return Err(Unreadable::OtherVersion {
                transaction: TransactionId(stored.id),
                version: stored.version,
            });
        }
        Ok(Line {
            transaction: TransactionId(self.transaction_id),
            version: self.version,
            how,
            changed_by: UserId(self.changed_by),
            changed_at,
            document: stored.typed()?,
        })
    }
}

/// `text`, the stored value of `field`, in the core's type for it.
fn value<T: FromStr>(field: &'static str, text: &str) -> Result<T, Unreadable> {
    text.parse().map_err(|_| Unreadable::Value {
        field,
        value: text.to_owned(),
    })
}

/// The one field of a document that every layout has.
#[derive(serde::Deserialize)]
struct StoredLayout {
    layout: i64,
}

/// A document of layout 1 as its JSON holds it (decision 283): every field must be there, an empty
/// one as null, and no other field may.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredDocument {
    #[serde(rename = "layout")]
    _layout: i64,
    id: i64,
    date: String,
    payee: String,
    memo: String,
    origin: String,
    version: i64,
    created_by: i64,
    created_at: String,
    updated_by: i64,
    updated_at: String,
    #[serde(deserialize_with = "nullable")]
    deleted_by: Option<i64>,
    #[serde(deserialize_with = "nullable")]
    deleted_at: Option<String>,
    postings: Vec<Object<StoredPosting>>,
}

/// A posting of a [`StoredDocument`].
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredPosting {
    id: i64,
    account_id: i64,
    #[serde(deserialize_with = "nullable")]
    account_place: Option<Vec<Object<StoredPart>>>,
    amount: i64,
    #[serde(deserialize_with = "nullable")]
    bank_date: Option<String>,
    #[serde(deserialize_with = "nullable")]
    import_row_id: Option<i64>,
    #[serde(deserialize_with = "nullable")]
    fingerprint: Option<String>,
    expects_mirror: i64,
}

/// A part of an account's place in a [`StoredPosting`].
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredPart {
    name: String,
    #[serde(deserialize_with = "nullable")]
    owner: Option<i64>,
}

impl StoredDocument {
    /// The document in `json`. Its layout is judged before any other field is read.
    fn parse(json: &[u8]) -> Result<StoredDocument, Unreadable> {
        let shape = |error: serde_json::Error| Unreadable::Shape {
            reason: error.to_string(),
        };
        let Object(StoredLayout { layout }) = serde_json::from_slice(json).map_err(shape)?;
        if layout != LAYOUT {
            return Err(Unreadable::Layout { found: layout });
        }
        let Object(document) = serde_json::from_slice(json).map_err(shape)?;
        Ok(document)
    }

    /// The document in the core's own types.
    fn typed(self) -> Result<Document, Unreadable> {
        if self.deleted_by.is_some() != self.deleted_at.is_some() {
            return Err(Unreadable::HalfRemoved);
        }
        Ok(Document {
            id: TransactionId(self.id),
            date: value("date", &self.date)?,
            payee: self.payee,
            memo: self.memo,
            origin: value("origin", &self.origin)?,
            version: self.version,
            created_by: UserId(self.created_by),
            created_at: value("created_at", &self.created_at)?,
            updated_by: UserId(self.updated_by),
            updated_at: value("updated_at", &self.updated_at)?,
            deleted_by: self.deleted_by.map(UserId),
            deleted_at: self
                .deleted_at
                .map(|text| value("deleted_at", &text))
                .transpose()?,
            postings: self
                .postings
                .into_iter()
                .map(|Object(posting)| posting.typed())
                .collect::<Result<_, _>>()?,
        })
    }
}

impl StoredPosting {
    /// The posting in the core's own types.
    fn typed(self) -> Result<DocumentPosting, Unreadable> {
        Ok(DocumentPosting {
            id: PostingId(self.id),
            account: AccountId(self.account_id),
            account_place: self.account_place.map(|parts| {
                parts
                    .into_iter()
                    .map(|Object(part)| PlacePart {
                        name: part.name,
                        owner: part.owner.map(UserId),
                    })
                    .collect()
            }),
            amount: Money::from_minor(self.amount),
            bank_date: self
                .bank_date
                .map(|text| value("bank_date", &text))
                .transpose()?,
            import_row_id: self.import_row_id,
            fingerprint: self.fingerprint,
            expects_mirror: match self.expects_mirror {
                0 => false,
                1 => true,
                other => {
                    return Err(Unreadable::Value {
                        field: "expects_mirror",
                        value: other.to_string(),
                    });
                }
            },
        })
    }
}

/// A value that may be null. Named on its field, it also makes the field one that must be there:
/// serde alone reads an absent `Option` as `None`.
fn nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

/// A `T` written as a JSON object. serde alone also reads a struct from a list of its values, which
/// no document of layout 1 holds.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                // serde's own words for an object.
                f.write_str("a map")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Object<T>, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }

        deserializer.deserialize_map(ObjectVisitor(PhantomData))
    }
}

/// Every line of the entry `id` in the order of its versions, whether the entry is live, removed
/// or gone; empty when there is none. The first line that cannot be read is the refusal
/// ([`ChangeLogError::Unreadable`]).
pub async fn lines(
    conn: &mut sqlx::SqliteConnection,
    id: TransactionId,
) -> Result<Vec<Line>, ChangeLogError> {
    sqlx::query_as!(
        StoredLine,
        r#"SELECT transaction_id AS "transaction_id!: i64", version AS "version!: i64", how AS "how!: String", changed_by AS "changed_by!: i64", changed_at AS "changed_at!: String", document AS "document: Vec<u8>" FROM change_log WHERE transaction_id = ?1 ORDER BY version"#,
        id
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .map(StoredLine::read)
    .collect()
}

/// The line of the entry `id` at `version`, or `None` when there is none; a line that cannot be
/// read is a refusal ([`ChangeLogError::Unreadable`]).
pub async fn line(
    conn: &mut sqlx::SqliteConnection,
    id: TransactionId,
    version: i64,
) -> Result<Option<Line>, ChangeLogError> {
    sqlx::query_as!(
        StoredLine,
        r#"SELECT transaction_id AS "transaction_id!: i64", version AS "version!: i64", how AS "how!: String", changed_by AS "changed_by!: i64", changed_at AS "changed_at!: String", document AS "document: Vec<u8>" FROM change_log WHERE transaction_id = ?1 AND version = ?2"#,
        id,
        version
    )
    .fetch_optional(conn)
    .await?
    .map(StoredLine::read)
    .transpose()
}

/// Writes the history line of the entry `id` for the version it now has, as `how`: one statement,
/// the SELECT of migration 0003's first lines narrowed to this entry, so that the line holds the
/// entry as stored and takes who and when from the entry's own stamps, exactly as the update does.
/// Each write calls it after its last statement, in its own write transaction. It must write
/// exactly one line: none written (the entry is gone, or its last change names nobody in the
/// book; `RowNotFound`) or a line already there for that version (the unique index's error) is an
/// error, which fails the write. A change of the SELECT here is a change there (decision 283).
pub(crate) async fn record(
    tx: &mut WriteTransaction,
    id: TransactionId,
    how: How,
) -> Result<(), sqlx::Error> {
    let how = how.as_str();
    let written = sqlx::query!(
        r#"INSERT INTO change_log (transaction_id, version, how, changed_by, changed_at, document)
WITH RECURSIVE account_place (id, place) AS (
    SELECT id, json_array(json_object('name', name, 'owner', owner_user_id))
    FROM accounts WHERE parent_id IS NULL
    UNION ALL
    SELECT child.id, json_insert(parent.place, '$[#]',
               json_object('name', child.name, 'owner', child.owner_user_id))
    FROM accounts AS child JOIN account_place AS parent ON child.parent_id = parent.id
)
SELECT t.id, t.version, ?2,
       CASE WHEN t.deleted_at IS NULL THEN t.updated_by ELSE t.deleted_by END,
       CASE WHEN t.deleted_at IS NULL THEN t.updated_at ELSE t.deleted_at END,
       json_object('layout', 1, 'id', t.id, 'date', t.date, 'payee', t.payee,
           'memo', t.memo, 'origin', t.origin, 'version', t.version,
           'created_by', t.created_by, 'created_at', t.created_at,
           'updated_by', t.updated_by, 'updated_at', t.updated_at,
           'deleted_by', t.deleted_by, 'deleted_at', t.deleted_at,
           'postings', json((
               SELECT json_group_array(json_object('id', p.id, 'account_id', p.account_id,
                   'account_place', json(ap.place), 'amount', p.amount,
                   'bank_date', p.bank_date, 'import_row_id', p.import_row_id,
                   'fingerprint', p.fingerprint, 'expects_mirror', p.expects_mirror)
                   ORDER BY p.id)
               FROM postings AS p LEFT JOIN account_place AS ap ON ap.id = p.account_id
               WHERE p.transaction_id = t.id)))
FROM transactions AS t
WHERE EXISTS (
    SELECT 1 FROM users AS u
    WHERE u.id = CASE WHEN t.deleted_at IS NULL THEN t.updated_by ELSE t.deleted_by END)
  AND t.id = ?1
ORDER BY t.id"#,
        id,
        how
    )
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if written == 1 {
        Ok(())
    } else {
        Err(sqlx::Error::RowNotFound)
    }
}
