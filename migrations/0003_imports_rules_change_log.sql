-- Milestone 3 slices 1 and 1a: the import tables (formats, imports and their rows), the rules,
-- each person's Whose pick, the history of every entry, the import columns of postings, the time
-- Start here was done, and one name for one owner in one place (SPEC 7, decisions 243, 260, 261,
-- 263, 264, 283 to 285 and 288). The columns of later milestones are not here: the tags, the
-- review queue and the statements bring their own tables and columns with milestones 6, 5 and 9.
--
-- sqlx checksums this file's exact bytes, comments included, and refuses to start against a
-- database whose record of migration 3 differs, so the file is frozen once v0.3.0 is tagged
-- (SPEC 5.5). Until then later slices of milestone 3 add to it, and a database a build in between
-- wrote is thrown away (decision 285).
--
-- Conventions: 0002's (decisions 56 and 92), and every CHECK has a name, the table first and then
-- what the rule keeps, so that a later migration can change one by name (decision 260). Every
-- table is STRICT; every foreign key is ON DELETE RESTRICT; every unique rule is a named index;
-- the ids of imports, import_rows and rules are AUTOINCREMENT, since an undo or a person deletes
-- their rows and a number is never given out twice; a column that holds JSON holds valid JSON; no
-- column has a default but postings.expects_mirror, which a table that holds rows needs. Dates and
-- timestamps are written only from Rust, never from SQLite's clock (SPEC 5.4). Nothing here needs
-- an SQLite newer than 3.51.3 (README, Database and sqlx).

-- A saved format: how one bank's CSV file is read.
CREATE TABLE import_profiles (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    default_account_id INTEGER REFERENCES accounts (id) ON DELETE RESTRICT,
    config TEXT NOT NULL CONSTRAINT import_profiles_config_is_json CHECK (json_valid(config)),
    config_fingerprint_hash TEXT NOT NULL CONSTRAINT import_profiles_config_fingerprint_hash_is_hex CHECK (
        length(config_fingerprint_hash) = 64 AND config_fingerprint_hash NOT GLOB '*[^0-9a-f]*'
    ),
    created_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at TEXT NOT NULL CONSTRAINT import_profiles_created_at_is_a_timestamp CHECK (
        created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'
        AND strftime('%Y-%m-%dT%H:%M:%SZ', created_at, '+0 seconds') IS created_at
    ),
    updated_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    updated_at TEXT NOT NULL CONSTRAINT import_profiles_updated_at_is_a_timestamp CHECK (
        updated_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'
        AND strftime('%Y-%m-%dT%H:%M:%SZ', updated_at, '+0 seconds') IS updated_at
    )
) STRICT;

CREATE UNIQUE INDEX import_profiles_name ON import_profiles (name);

-- One file taken in for one account. The profile and the hash copied from it are empty for an
-- import from a format without a CSV profile (decision 243); the dates and the count are filled
-- at the import's end (W4 step 6). No count of the outcomes is stored.
CREATE TABLE imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    profile_id INTEGER REFERENCES import_profiles (id) ON DELETE RESTRICT,
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE RESTRICT,
    selector_value TEXT,
    file_name TEXT NOT NULL,
    file_sha256 TEXT NOT NULL CONSTRAINT imports_file_sha256_is_hex CHECK (
        length(file_sha256) = 64 AND file_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    header TEXT CONSTRAINT imports_header_is_json CHECK (header IS NULL OR (json_valid(header))),
    config_fingerprint_hash TEXT CONSTRAINT imports_config_fingerprint_hash_is_hex CHECK (
        config_fingerprint_hash IS NULL
        OR (
            length(config_fingerprint_hash) = 64
            AND config_fingerprint_hash NOT GLOB '*[^0-9a-f]*'
        )
    ),
    min_date TEXT CONSTRAINT imports_min_date_is_a_date CHECK (
        min_date IS NULL
        OR (
            min_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
            AND date(min_date, '+0 days') IS min_date
        )
    ),
    max_date TEXT CONSTRAINT imports_max_date_is_a_date CHECK (
        max_date IS NULL
        OR (
            max_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
            AND date(max_date, '+0 days') IS max_date
        )
    ),
    row_count INTEGER CONSTRAINT imports_row_count_is_not_negative CHECK (
        row_count IS NULL OR row_count >= 0
    ),
    imported_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    imported_at TEXT NOT NULL CONSTRAINT imports_imported_at_is_a_timestamp CHECK (
        imported_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'
        AND strftime('%Y-%m-%dT%H:%M:%SZ', imported_at, '+0 seconds') IS imported_at
    ),
    CONSTRAINT imports_dates_are_a_pair CHECK ((min_date IS NULL) = (max_date IS NULL))
) STRICT;

CREATE UNIQUE INDEX imports_account_file_sha256 ON imports (account_id, file_sha256);

-- Every row of an import and what became of it. It has no stamps: its import carries them. The
-- kept row is JSON, the array of its cells for a CSV row (decision 243).
CREATE TABLE import_rows (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    import_id INTEGER NOT NULL REFERENCES imports (id) ON DELETE RESTRICT,
    row_index INTEGER NOT NULL CONSTRAINT import_rows_row_index_is_not_negative CHECK (row_index >= 0),
    raw TEXT NOT NULL CONSTRAINT import_rows_raw_is_json CHECK (json_valid(raw)),
    date TEXT CONSTRAINT import_rows_date_is_a_date CHECK (
        date IS NULL
        OR (
            date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
            AND date(date, '+0 days') IS date
        )
    ),
    amount INTEGER,
    description TEXT,
    payee TEXT,
    memo TEXT,
    bank_id TEXT,
    fingerprint TEXT CONSTRAINT import_rows_fingerprint_is_hex CHECK (
        fingerprint IS NULL
        OR (length(fingerprint) = 64 AND fingerprint NOT GLOB '*[^0-9a-f]*')
    ),
    outcome TEXT NOT NULL CONSTRAINT import_rows_outcome_is_known CHECK (
        outcome IN (
            'created',
            'matched_transfer',
            'linked_manual',
            'skipped_duplicate',
            'skipped_deleted',
            'skipped_filtered',
            'review'
        )
    ),
    duplicate_of_posting_id INTEGER REFERENCES postings (id) ON DELETE RESTRICT
) STRICT;

CREATE UNIQUE INDEX import_rows_import_row_index ON import_rows (import_id, row_index);

-- What puts an imported row into its category by itself. No tags: they come with milestone 6.
CREATE TABLE rules (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    priority INTEGER NOT NULL CONSTRAINT rules_priority_is_positive CHECK (priority >= 1),
    name TEXT NOT NULL,
    enabled INTEGER NOT NULL CONSTRAINT rules_enabled_is_a_boolean CHECK (enabled IN (0, 1)),
    conditions TEXT NOT NULL CONSTRAINT rules_conditions_is_json CHECK (json_valid(conditions)),
    set_account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE RESTRICT,
    set_payee TEXT,
    created_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at TEXT NOT NULL CONSTRAINT rules_created_at_is_a_timestamp CHECK (
        created_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'
        AND strftime('%Y-%m-%dT%H:%M:%SZ', created_at, '+0 seconds') IS created_at
    ),
    updated_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    updated_at TEXT NOT NULL CONSTRAINT rules_updated_at_is_a_timestamp CHECK (
        updated_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'
        AND strftime('%Y-%m-%dT%H:%M:%SZ', updated_at, '+0 seconds') IS updated_at
    )
) STRICT;

CREATE UNIQUE INDEX rules_priority ON rules (priority);

-- The Whose pills a person has picked (decisions 246 and 264), one row a pill and no stamps: a
-- row naming a person is that person's pill, a row naming nobody is the Joint pill, as
-- accounts.owner_user_id says joint by NULL. A person without a row sees Everyone.
CREATE TABLE whose_picks (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    picked_user_id INTEGER REFERENCES users (id) ON DELETE RESTRICT
) STRICT;

CREATE UNIQUE INDEX whose_picks_user_person ON whose_picks (user_id, picked_user_id) WHERE picked_user_id IS NOT NULL;
CREATE UNIQUE INDEX whose_picks_user_joint ON whose_picks (user_id) WHERE picked_user_id IS NULL;

-- The history of every entry (decisions 218, 243, 261 and 283): one line for each version, with
-- who, when, how it came about and the entry as it then stood. transaction_id has no foreign key,
-- so that a line outlives its entry. The keys of how are the core's and grow with later slices, so
-- the column keeps their form and no list. A line without a document closes the history of an
-- entry removed for good.
CREATE TABLE change_log (
    id INTEGER PRIMARY KEY,
    transaction_id INTEGER NOT NULL,
    version INTEGER NOT NULL CONSTRAINT change_log_version_is_positive CHECK (version >= 1),
    how TEXT NOT NULL CONSTRAINT change_log_how_is_a_key CHECK (
        length(how) BETWEEN 1 AND 40 AND how NOT GLOB '*[^a-z_]*'
    ),
    changed_by INTEGER NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    changed_at TEXT NOT NULL CONSTRAINT change_log_changed_at_is_a_timestamp CHECK (
        changed_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'
        AND strftime('%Y-%m-%dT%H:%M:%SZ', changed_at, '+0 seconds') IS changed_at
    ),
    document TEXT CONSTRAINT change_log_document_is_json CHECK (
        document IS NULL OR (json_valid(document))
    )
) STRICT;

CREATE UNIQUE INDEX change_log_transaction_version ON change_log (transaction_id, version);

-- The import columns of a posting. No rule ties the bank's date to the import's row: a posting
-- matched in a finished statement keeps an empty bank date beside its row (W4 step 5b).
-- expects_mirror has the schema's one default: SQLite adds a NOT NULL column to a table that holds
-- rows only with a constant default (decision 92).
ALTER TABLE postings ADD COLUMN bank_date TEXT CONSTRAINT postings_bank_date_is_a_date CHECK (
    bank_date IS NULL
    OR (
        bank_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
        AND date(bank_date, '+0 days') IS bank_date
    )
);
ALTER TABLE postings ADD COLUMN import_row_id INTEGER REFERENCES import_rows (id) ON DELETE RESTRICT;
ALTER TABLE postings ADD COLUMN fingerprint TEXT CONSTRAINT postings_fingerprint_is_hex CHECK (
    fingerprint IS NULL
    OR (length(fingerprint) = 64 AND fingerprint NOT GLOB '*[^0-9a-f]*')
);
ALTER TABLE postings ADD COLUMN expects_mirror INTEGER NOT NULL DEFAULT 0 CONSTRAINT postings_expects_mirror_is_a_boolean CHECK (expects_mirror IN (0, 1));

CREATE UNIQUE INDEX postings_account_fingerprint ON postings (account_id, fingerprint) WHERE fingerprint IS NOT NULL;
CREATE UNIQUE INDEX postings_import_row ON postings (import_row_id) WHERE import_row_id IS NOT NULL;
CREATE INDEX postings_transaction ON postings (transaction_id);

-- The time Start here was done, for the whole book, with nobody named beside it (decisions 247,
-- 264 and 285).
ALTER TABLE book ADD COLUMN start_here_done_at TEXT CONSTRAINT book_start_here_done_at_is_a_timestamp CHECK (
    start_here_done_at IS NULL
    OR (
        start_here_done_at GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z'
        AND strftime('%Y-%m-%dT%H:%M:%SZ', start_here_done_at, '+0 seconds') IS start_here_done_at
    )
);

-- One name for one owner in one place (decisions 251, 263 and 288). 0002's index on a place and
-- a folded name let a name stand once in a place, whoever owned the account. Two partial indexes
-- take its place: where an account has an owner, its name is unique for that owner in that place;
-- where it has none (a joint account, a category, an account under Equity), it is unique among
-- the accounts without one. One index over place, owner and name would not do: SQLite counts two
-- NULL owners as different and would let two joint accounts of one name stand. The new rule is
-- the looser one, so no row of an older book can break it, and no table is rebuilt. The roots
-- keep accounts_root_name_folded.
DROP INDEX accounts_parent_name_folded;
CREATE UNIQUE INDEX accounts_parent_owner_name_folded ON accounts (parent_id, owner_user_id, name_folded) WHERE owner_user_id IS NOT NULL;
CREATE UNIQUE INDEX accounts_parent_name_folded_joint ON accounts (parent_id, name_folded) WHERE owner_user_id IS NULL;

-- The first lines of the history (decisions 261 and 283): one line for the current version of
-- every entry already in the book, live or removed, by whoever last set it and at that time; for a
-- removed entry that is its remover, since a removal leaves the updated pair as it was (decision
-- 100). Both are copied from the entry; no clock is read. The core writes its own lines with this
-- same SELECT, narrowed to one entry and with its own key (nage-core's change_log), so the two
-- hold the same document for the same entry: a change here is a change there. account_place is the
-- account's place from its root down, each part's name and whose it is, the owner's number or null.
-- json(...) makes JSON of a value that came through a table or a subquery, which hands it on as
-- plain text.
--
-- What a damaged book meets here (decision 283). A side whose account is missing or cut off from
-- its root stays in its line, its account_place null: the LEFT JOIN keeps it. An entry whose last
-- change names nobody in the book gets no line, since a line names a person, and nage check then
-- reports that entry. A row that already breaks a CHECK, which no version of Nage writes, can
-- stop the update, which then fails whole, with nothing lost: a first line carries the entry's
-- own rules for a version and a time, and SQLite tests a table's rows against its CHECKs when
-- ALTER TABLE adds a column to a STRICT table, as to postings and book above, whether or not the
-- new column carries a CHECK of its own.
INSERT INTO change_log (transaction_id, version, how, changed_by, changed_at, document)
WITH RECURSIVE account_place (id, place) AS (
    SELECT id, json_array(json_object('name', name, 'owner', owner_user_id))
    FROM accounts WHERE parent_id IS NULL
    UNION ALL
    SELECT child.id, json_insert(parent.place, '$[#]',
               json_object('name', child.name, 'owner', child.owner_user_id))
    FROM accounts AS child JOIN account_place AS parent ON child.parent_id = parent.id
)
SELECT t.id, t.version, 'at_update',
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
ORDER BY t.id;
