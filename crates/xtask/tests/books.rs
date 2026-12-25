//! The committed book of milestone 2 against a fresh seed (assumption A15 of PLAN M2 slice 8,
//! decisions 161 and 287): `cargo xtask seed` run into a temporary folder writes the same rows as a
//! copy of `fixtures/books/v0.2.0.sqlite` holds once it is updated, bookkeeping times, salts, hashes
//! and the key of a history line left out. The committed book is released and never written again;
//! it is read through a copy only.

use std::path::Path;
use std::process::Command;

use nage_core::password::{self, Verification};
use nage_core::storage::{Storage, StorageOptions};
use nage_core::test_support::{TestDir, assert_no_side_files, book_rows, fixture_copy, migrate};
use nage_core::users;

/// The fixtures' README, relative to this crate's manifest directory.
const README: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/README.md");

/// The committed book of milestone 2, relative to this crate's manifest directory.
const BOOK: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/books/v0.2.0.sqlite"
);

/// Runs `xtask seed --out <out>` and asserts that it exited 0 and left the file.
#[track_caller]
fn seed_into(out: &Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("seed")
        .arg("--out")
        .arg(out)
        .output()
        .unwrap_or_else(|err| panic!("cannot run xtask seed --out {}: {err}", out.display()));
    assert_eq!(
        output.status.code(),
        Some(0),
        "exit code of `xtask seed --out {}` ({}); stderr:\n{}",
        out.display(),
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        out.is_file(),
        "{} does not exist after xtask seed exited 0",
        out.display()
    );
}

/// The test password `fixtures/README.md` prints: the text between the backticks after "the test
/// password".
fn documented_password() -> String {
    let readme =
        std::fs::read_to_string(README).unwrap_or_else(|err| panic!("cannot read {README}: {err}"));
    let after = readme
        .split_once("the test password `")
        .map(|(_, after)| after)
        .unwrap_or_else(|| panic!("{README} prints no test password"));
    let (password, _) = after
        .split_once('`')
        .unwrap_or_else(|| panic!("{README}'s test password has no closing backtick"));
    password.to_owned()
}

/// `rows` with the key of every history line, which must be `key`, taken out: the one column in
/// which the update's first lines and the core's own differ. There must be such a line for each
/// transaction.
fn without_the_key(rows: Vec<String>, key: &str) -> Vec<String> {
    let entries = rows
        .iter()
        .filter(|line| line.starts_with("transactions "))
        .count();
    let mut logged = 0_usize;
    let rows = rows
        .into_iter()
        .map(|line| {
            if !line.starts_with("change_log ") {
                return line;
            }
            logged = logged.saturating_add(1);
            let (before, after) = line
                .split_once(&format!(" how={key} "))
                .unwrap_or_else(|| panic!("a history line whose key is not {key}: {line}"));
            format!("{before} {after}")
        })
        .collect();
    assert!(entries > 0, "the book holds no transaction");
    assert_eq!(logged, entries, "history lines with the key {key}");
    rows
}

/// A fresh seed and an updated copy of the committed `fixtures/books/v0.2.0.sqlite` hold the same
/// rows, as `test_support::book_rows` reads them (sqlx's bookkeeping times and the password hashes
/// with their salts left out), table for table and row for row, and in the history every column but
/// the key: the update's first lines and the core's own hold the same document for the same entry,
/// letter for letter, with the same who and when. The committed file, which is released, is only
/// copied and gets no side file.
///
/// Proves: decision 161 (assumption A15: a stale committed book fails), decisions 283 and 287 (the released book updated equals a fresh seed, the first lines equal the core's but for the key)
#[tokio::test]
async fn the_committed_v0_2_0_book_updated_equals_a_fresh_seed() {
    let dir = TestDir::new();
    let fresh = dir.path().join("fresh.sqlite");
    seed_into(&fresh);
    let (_copy_dir, copy) = fixture_copy("0.2.0");
    let storage = Storage::open(&copy, &StorageOptions::default())
        .await
        .unwrap_or_else(|err| panic!("cannot open the copy {}: {err}", copy.display()));
    let report = migrate(&storage).await;
    assert_eq!(report.applied, 1, "changes applied to the copy");
    storage.close().await;

    let seeded = without_the_key(book_rows(&fresh).await, "created");
    let committed = without_the_key(book_rows(&copy).await, "at_update");
    assert!(
        committed.iter().any(|line| line.starts_with("postings ")),
        "the committed book holds no posting: {committed:#?}"
    );
    assert_eq!(
        committed, seeded,
        "the rows of the committed v0.2.0 book, updated, against a fresh seed; the book is released, so the seed or the update is what changed"
    );
    assert_no_side_files(
        Path::new(BOOK),
        "beside the committed book after its copy was read",
    );
}

/// Each user of a copy of the committed `fixtures/books/v0.2.0.sqlite` (sam and alex) signs in with
/// the test password `fixtures/README.md` prints, and each stored hash names SPEC 5.3's parameters
/// (m=19456, t=2, p=1), so a copied book carries no weak hash and no hash of another password.
///
/// Proves: decision 161, ruling P10 (each user of v0.2.0 signs in with the password fixtures/README.md prints; each hash carries m=19456, t=2, p=1)
#[tokio::test]
async fn the_committed_books_users_sign_in_with_the_documented_password() {
    let password = documented_password();
    assert!(
        !password.is_empty(),
        "{README} prints an empty test password"
    );
    let (_copy_dir, copy) = fixture_copy("0.2.0");
    let storage = Storage::open(&copy, &StorageOptions::default())
        .await
        .unwrap_or_else(|err| panic!("cannot open the copy {}: {err}", copy.display()));
    let mut conn = storage
        .reader()
        .acquire()
        .await
        .unwrap_or_else(|err| panic!("cannot acquire a reader: {err}"));
    for username in ["sam", "alex"] {
        let credentials = users::user_by_username(&mut conn, username)
            .await
            .unwrap_or_else(|err| panic!("cannot look {username} up: {err}"))
            .unwrap_or_else(|| panic!("the committed book has no user {username}"));
        assert!(
            credentials
                .password_hash
                .starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{username}'s stored hash does not carry SPEC 5.3's parameters"
        );
        assert_eq!(
            password::verify(&password, &credentials.password_hash),
            Verification::Verified,
            "{username} does not sign in with the password {README} prints"
        );
        assert_eq!(
            password::verify("another long password", &credentials.password_hash),
            Verification::WrongPassword,
            "{username} signs in with another password"
        );
    }
    drop(conn);
    storage.close().await;
    assert_no_side_files(
        Path::new(BOOK),
        "beside the committed book after its copy was opened",
    );
}
