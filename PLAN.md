# Nage v1 Plan

Status: draft 2, 2026-10-26, amended through milestone 2 (its slices ticked; SPEC decisions 38 to 209) and re-ordered for the widened version 1 at the scope session after it (SPEC decisions 210 to 243); the design session that followed says how the pages are laid out and worded (SPEC decisions 244 to 259, DESIGN.md), and milestone 3's planning cut that milestone into its slices (SPEC decisions 260 to 270). Companion to SPEC.md (draft 3). The spec says what v1 is; this plan says in what order it gets built, what each step proves, and when the household starts using it. Draft 2 folds in two independent reviews: a consistency review of both documents and a skeptical-implementer review of milestones 1 to 3.

## 1. How the plan works

### 1.1 Milestones and slices

- Thirty-five milestones in four stages (SPEC decision 210): the books (3 to 15), the plans (16 to 25), what you own (26 to 30), the household and the door (31 to 35). `v1.0.0` follows milestone 25. Each milestone is a coherent feature the household can use after it merges, except milestone 1, which is the skeleton and the pipeline. The first plan had eight; SPEC decision 217 holds the key from its numbers to these.
- Milestones 1 to 4 are written out in slices. Milestones 5 to 35 are described in section 3 by what they hold; where the first plan had already cut their slices those are carried over, word for word but for what SPEC decision 217 moved between milestones 5 and 6 and for what is marked as added. A milestone's slices are cut, and its questions asked, at its own planning. A milestone whose planning finds it larger than L is split there by a decision row, which also says what becomes of the numbers after it. Milestone 3's planning found it about one and a half L; the maintainer kept it whole, and SPEC decision 262 sets this rule aside for that milestone alone.
- Each milestone is split into vertical slices. A slice goes through every layer it touches: migration, core operation, `nage check` query, route and template, tests, phone layout. A slice is done when its tests pass, the local checks in the README's Commands table are green and it is independently reviewed; once CI (milestone 1 slice 5) and the e2e projects (slice 7) exist, done also means its tests run in CI and its screen passes the phone check that applies to it (1.3, item 3), those gates discharged for the earlier slices when the two slices land (SPEC decision 49), except the busy page's rule 1 check, which waited for milestone 2 slice 6 with the checks of slice 5's sign-in and change-password pages and the home page's own (SPEC decisions 74, 115 and 121).
- Slices within a milestone are ordered so the branch is always runnable: a schema slice precedes the code that queries it, because queries are checked at compile time. A later slice may be cut from a milestone if it runs long; the milestone's usable outcome may not.

### 1.2 Process

- Branch `m<N>-<slug>` from `main`; one PR per milestone; CI green; the maintainer reviews and merges. Nothing merges red. Only the two commits before milestone 1 (SPEC.md and PLAN.md, then a PLAN.md change that requires the fixture guard's deny-list secret only once a fixture exists) landed on `main` without a pull request; since milestone 1, `main` changes only by a fast-forward to a pull request's reviewed head, which marks the pull request merged (SPEC decision 79).
- A regression found after a deploy may land through a `fix/<slug>` PR, tagged `v0.N.x` (SPEC decision 30), or `v1.N.x` after 1.0 (SPEC decision 210).
- The PR description has five sections: what landed; how to try it (numbered steps, phone included); SPEC coverage (W, R and INV ids); what was deferred and why; spec amendments, each with its row in SPEC.md section 2.
- Versioning: the PR bumps the workspace version to `0.N.0` (milestone 1's `0.1.0` was set in slice 1, and milestone 2's `0.2.0` came with its slice 9, SPEC decision 190); after the merge the maintainer pushes `v0.N.0`, which runs the release workflow from milestone 2 on (milestone 1's `v0.1.0` runs nothing, SPEC decision 81; a tag pushed by a workflow would not trigger it). The workflow builds the amd64 image `ghcr.io/bngoller/nage:0.N.0` (exact tags only, no `latest`), refuses a tag that is not `v` plus the Cargo version, not annotated or not on `main`, and publishes the image and then the Release page with the packed program, its licence and `SHA256SUMS` (SPEC decisions 166 and 171). 0.2.0 was tried on the maintainer's laptop (SPEC decision 172); a real book starts with 0.3.0, on the household server or wherever the maintainer keeps it until the server gets Nage, and the place that holds it is updated at each tag from then on (SPEC decisions 212 and 269). Where a later milestone of this plan says "the server" or "deployed", it means that place. The numbers run to `0.25.0`; `1.0.0` follows milestone 25, and milestones 26 to 35 are `1.1.0` to `1.10.0` (SPEC decision 210).
- Spec changes happen in the same PR as the code that needs them, never silently. A non-goal from SPEC.md section 4 is not built, even when it is easy; the PR template asks.
- Fixed from milestone 1: Rust stable pinned in `rust-toolchain.toml`; sqlx compile-time-checked queries with `.sqlx` committed and `cargo sqlx prepare --check` in CI (the closest thing to a typecheck for SQL); `#![forbid(clippy::float_arithmetic)]` in `nage-core` (INV-3, SPEC decision 39); `cargo deny` with the license check blocking and the advisory check on a schedule (SPEC decision 36); `insta` for goldens; `proptest` for invariants and for parser robustness (no nightly-only fuzzer); Playwright in `e2e/` with two projects (SPEC decision 31), Node a test-time dependency only, pinned with a committed lockfile.

### 1.3 Definition of done, every milestone

1. CI green: fmt, clippy, check, sqlx prepare check, deny licenses, unit, property and golden tests, HTTP tests, `nage check` over every scenario database, migration tests, the fixture guard, the Docker build with container smoke, and the e2e suite.
2. Every SPEC invariant the milestone introduces has the test its SPEC row names; those marked Check also have a `nage check` query and a test that corrupts a database and sees the id reported.
3. Phone checks: the pages SPEC 10.3 names (home, login, setup, categorize queue, register, quick entry, reconcile) pass the full check in the `webkit-phone` project (no page-level horizontal scroll, interactive elements outside running text at least 44×44 CSS px); every other new screen only has no page-level horizontal scroll. From milestone 4 a Chromium phone chain runs the same checks (SPEC decision 216).
4. After the merge and the deploy, the maintainer follows the PR's "how to try it" steps on the household server (from milestone 2; milestone 2's steps are followed on the maintainer's laptop before the tag, on the final build behind an HTTPS proxy (Caddy with a certificate of its own), from one phone, on a made-up book, and the scripted part again on the published image after the release, SPEC decisions 172, 203 and 204; from milestone 3 the steps are followed where the real book lives, SPEC decisions 212 and 269). A failure there goes through the fix lane.
5. The PR includes a seeded scenario database `fixtures/books/v0.<N>.0.sqlite` (named for its version, so `v1.<N>.0.sqlite` from milestone 26), generated by the `xtask seed` command through core operations, for the migration tests of later milestones. Milestone 1's, produced in slice 3, is a freshly migrated database with no book row.

## 2. Milestone overview

| M | Name | Usable outcome after merge | SPEC coverage | Size |
|---|------|----------------------------|---------------|------|
| 1 | Skeleton and pipeline | `docker compose up` serves a page and `/health`; CI, lint, typecheck, tests, Docker and browser smoke all green | 5.2 in part, 5.3 in part, 5.4 in part, 5.5 in part, 7 in part, 11 | S |
| 2 | Setup, login, chart of accounts, first deploy | The maintainer signs in from a phone (the second household member's first sign-in comes with milestone 6, SPEC decision 214), builds the chart, sets provisional opening balances, sees balances | W1, W2 (without the balance-only field and without the later-balance helper of SPEC decision 103), 5.1, 5.3, 5.4, 5.5, 6.2, 6.3, 6.6 but the later-balance helper (SPEC decision 103) and the import preview's warning (milestone 3 slice 5a), 6.10 but its averages bullet (SPEC decision 89), INV-1 to 6, 7 for the opening balance (SPEC decision 100), 8 to 13, 25 for the home page's balances (SPEC decision 119), 26 to 28; self-service password change from W14 | L |
| 3 | Import, rules, register, income vs expense | The must-nail workflow, where the real book lives (SPEC decision 269): import a month per account, categorize by rule and inline pick into income and expense accounts, see where money went; every change written down from the first entry | W3, W4 (steps 5a, 5e, undo), rules half of W6, R1, R2, INV-7, 15 to 19; decisions 212, 218 and 243; the pages as designed, decisions 244 to 259; as planned, decisions 260 to 270 | L and a half (SPEC decision 262) |
| 4 | Helpers | A statement loaded through `nage import`, by a person or by their assistant; the About page with Report a problem; every page checked on an Android-size phone; an opening balance worked out from a later balance | decisions 103, 215, 216 and 219; decision 244 for the version line's place | M |
| 5 | Transfers and the review queue | Transfers between imported accounts and members net out in any import order; near-duplicates caught on import | W4 (steps 5b, 5d, the sweep), W5 but its manual-match kind, W9 but its hand-typed parts, INV-16, 20, 21; decision 256 | L |
| 6 | Manual entry, editing, categorize queue, tags | Cash expenses from a phone, splits, fixing mistakes, fast categorization, tags; hand-entered rows recognised on import; the second household member's first sign-in | queue half of W6, W7, W8, W13, W4 step 5c, the rest of W5 and W9, INV-25; decision 214; decisions 254 and 255 | L |
| 7 | Shops and the comforts | One name per shop, with its page; mixed shops wait; a month sorted with the keyboard; many entries changed at once; Undo | decisions 220 and 221 and 257 | L |
| 8 | More ways in | OFX, QFX and QIF files; a month's files in one upload | decision 222 | M |
| 9 | Reconciliation | Each account ticked to its statement; reconciled postings locked; the month as a checklist on Home | W10, INV-22 to 24; decision 223 | M |
| 10 | Balance sheet, trends, balance-only accounts | Net worth at any date and as a chart over the years, twelve-month trends, retirement and house balances | W11, R3, R4, full period pickers, INV-14; decision 223 | M |
| 11 | Looking back | The year on one page, what changed, kept and earned, who spent what, essentials and extras, more charts | decision 223 | L |
| 12 | Finding and marking | One search over everything; the tax-year page; a project's page; a note on a month | decision 223 | M |
| 13 | An account in another currency | Such an account's entries imported, sorted, listed and checked against its statement in its own currency | decision 224 | L |
| 14 | Converting between the two | Conversions both ways shown once; revaluing; every report in the book's currency | decision 224 | L |
| 15 | Keeping it safe | User admin in the UI, Settings with the check, a backup button and a backup each night, exports; the first pass over look and feel | rest of W14, W15; decisions 225 and 240 | L |
| 16 | Repeating entries | A bill or a pay that comes back is expected, recognised when the bank brings it, and can be skipped, changed or stopped | decision 226 | L |
| 17 | What's coming | What repeats is found; bills and pay coming up on Home; renewals and other dates | decision 226 | M |
| 18 | Limits and bars | A limit per category, bars, what is left to spend | decision 227 | M |
| 19 | The balance ahead | An account's coming weeks with its lowest point; the calendar of a month's money | decisions 223 and 228 | M |
| 20 | Goals | Goals that own their share of an account: a saving, a big purchase, an education, a cushion | decision 229 | L |
| 21 | Loans | Loans that know their rate and term; which debt first; mortgage choices | decision 230 | L |
| 22 | Money owed back | One list of what is owed back, by anyone | decision 231 | M |
| 23 | The long view | Three lines to the age the money lasts; a net worth target | decision 232 | M |
| 24 | The plan | What if; the plan page; the yearly check-up; the insurance check; the second pass | decisions 233 and 240 | L |
| 25 | Hardening, performance, 1.0 | The performance budget met at 100k postings, the migration suite, the guide, the checklist; v1.0.0 | 10.4, 10.5; decision 225 | L |
| 26 | Funds and shares | What each investment account holds, its worth, what was put in against what it grew | decision 234 | L |
| 27 | More on holdings | The split by kind; what the holdings paid | decision 234 | M |
| 28 | Sheltered accounts | TFSA, RRSP and RESP with what was put in, the room left and the grant, under Canada's rules | decision 235 | L |
| 29 | Income tax, federal | Federal tax on pay and withdrawals estimated | decision 236 | L |
| 30 | Income tax, the provinces | Every province and territory; which sheltered account first; the long view with room and tax; the third pass | decisions 232, 236 and 240 | L |
| 31 | One sign-in | The sign-in lives in the install, not in a book | decision 237 | L |
| 32 | More books | Several books switched on the page behind a person's name; who opens which; the practice book | decisions 221, 237 and 244 | L |
| 33 | People | Look-only users; a second step at sign-in; a colour, a look and an order of one's own | decision 238 | L |
| 34 | Home and history | Who changed what; since you last looked; Home arranged by each user | decisions 218 and 221 | L |
| 35 | The door | A household's own assistant reads and adds through a keyed door; the fourth pass | decisions 219 and 240 | L |

Size is relative, not a date: S is under a week of focused work, M one to two weeks, L two to three. Milestones 3 to 35 are twenty-two L and eleven M; milestone 3 is counted as one L here, though its own planning measured it at about one and a half and it stayed whole (SPEC decision 262). The sizes of 4 to 35 are estimates. An independent estimator read an earlier cut of this list against the code and put the whole at about twenty-seven L, sixteen to twenty-two months at the pace of milestones 1 and 2 (SPEC decision 210); this table was cut to that estimate and comes to a little more, a year and a half to two years, with `v1.0.0` after milestone 25.

## 3. Milestones

### Milestone 1: skeleton and pipeline

Goal: a repository where every later change is proven by the same pipeline. No feature code.

Usable outcome: `docker compose up` on a laptop serves a placeholder page and `/health`; every CI gate exists and is green.

Slices:

1. [x] **Workspace.** Cargo workspace with `crates/nage-core`, `crates/nage-web`, `crates/nage` (the binary) and `crates/xtask`; `rust-toolchain.toml`; `rustfmt.toml`; workspace lints with clippy warnings denied and the float lint in core; `deny.toml` with the license allowlist; `LICENSE` (AGPL-3.0); `.gitignore`; `.editorconfig`; a README with status, local run and dev setup; the pull request template with the five sections from 1.2.
2. [x] **Binary and server.** `nage --version`; `nage serve` with the configuration defaults of SPEC 5.2 (bind `127.0.0.1:8787`, data directory `./data` created with `backups/`, `NAGE_TZ` validated at start); `nage health` (target derived from the bind address, two-second timeout, exit 0 only on 200, a plain HTTP client without TLS); axum with `/health` (JSON `version` and `ok`; 503 when the database does not answer), `/static/*` embedded with content-hashed URLs (htmx pinned, Pico CSS classless build, `app.css`), and a placeholder `/` on the base layout; the response headers of SPEC 5.3 on every response; graceful shutdown on SIGTERM and SIGINT; `tracing` logs with the hygiene rule of 5.2.
3. [x] **Storage.** Two sqlx pools as in SPEC 5.4: a one-connection writer whose transactions begin with `BEGIN IMMEDIATE`, and a read pool; the PRAGMAs; a 503 "busy" page when the busy timeout is exhausted. Migrations with `0001_init.sql` creating the final `book` table (`CHECK (id = 1)`, minor digits 0 to 3, no trigger), applied by `serve`. One compile-time-checked query so the offline check checks something: `/health` counts the book rows. The sqlx workflow written down in the README: a committed `.env` with `DATABASE_URL=sqlite:target/dev.sqlite` (the dev database) and `SQLX_OFFLINE=true`, so every build is offline and `cargo sqlx prepare` goes live by itself, `cargo build` then `cargo sqlx database setup` to create it, `cargo sqlx prepare --workspace -- --all-targets` after any query change, `SQLX_OFFLINE=true` in the Dockerfile (no CI job sets it: the committed `.env` already makes every build offline, SPEC decision 64), sqlx-cli pinned to the sqlx version, `migrate!("../../migrations")` from the core crate, explicit type overrides on every query (the Money and Date newtypes arrive in milestone 2 slice 1, their sqlx impls with milestone 2 slice 3's first query, SPEC decision 89), the query builder allowed for filters, search and pagination. Timestamps as RFC 3339 UTC written from Rust only. The slice also produces `fixtures/books/v0.1.0.sqlite` through `xtask seed` (section 1.3, item 5) and adds `tempfile` for tests.
4. [x] **Test harness.** A per-test temporary data directory helper on `tempfile` (added in slice 3); the `/health` tests on a migrated (200) and on an unmigrated (503) database, written in slice 3, kept; `insta` with one snapshot (the `/health` body with the version redacted); `proptest` behind nage-core's `test-support` feature with its config (SPEC decision 59), so the first real properties in milestone 2 need no plumbing.
5. [x] **CI.** `ci.yml` with jobs: fmt, clippy, check (all targets), sqlx prepare check (migrates a fresh database first), deny licenses, test, fixture-guard, docker (build the image, start it with an empty volume, run `nage health` inside it), e2e (build the binary, run Playwright). Rust caching; Playwright browsers installed with their dependencies on every run, not cached (SPEC decision 75). A scheduled `advisories.yml` that runs `cargo deny check advisories` and opens an issue on failure. (Slice 5 ships the first six jobs and `advisories.yml`; the docker, e2e and fixture-guard jobs arrive with slices 6, 7 and 8, decision 64.) The release workflow arrives in milestone 2.
6. [x] **Docker.** Multi-stage `Dockerfile`: a Rust builder producing a static `x86_64-unknown-linux-musl` binary with SQLite bundled and the time-zone database embedded; a distroless static runtime; `/data` pre-created and owned by uid 1000; `NAGE_DATA_DIR=/data`, `NAGE_BIND=0.0.0.0:8787`; an exec-form `HEALTHCHECK` calling `nage health`. A local `compose.yaml` for development; and its CI job: build the image, start it with an empty volume, run `nage health` inside it.
7. [x] **Playwright.** `e2e/` with the two projects of SPEC decision 31: `chromium-desktop` (1280×800) and `webkit-phone` (the iPhone 13 profile: a 390×844 screen, a 390×664 viewport). A `webServer` entry per project, each on its own port with its own freshly created temporary data directory, `reuseExistingServer` off; the phone-check helper (page-level scroll width, tap-target size); one smoke test: `/` shows the title, `/health` returns 200; and its CI job: build the binary, run Playwright, the browsers installed with their dependencies on every run (SPEC decision 75).
8. [x] **Fixture intake and guard.** `fixtures/README.md` with the anonymization checklist (section 6), the directory layout and the `expected.json` schema; the guard script and its CI job: it scans every file under `fixtures/` by type, with a layout check (SPEC decision 77), fails on any digit run of seven or more, in a CSV line, a JSON string or key or a book's TEXT value, that is not a date or an amount and does not start with the reserved prefix `999`, and fails on any token from a deny list read from an Actions secret. The secret is required only once `fixtures/csv/` holds a fixture: before that a missing secret is skipped with a notice, so milestones 1 and 2 do not depend on it; after that a missing secret fails the job. A real export never enters the repository: the maintainer anonymizes a copy outside it, and the anonymized fixtures are committed only in milestone 3's PR, once the guard is live (SPEC decision 76).

Out of scope: any table beyond `book`, any form, auth, `nage check`, the pre-migration backup, `nage migrate`, the release workflow.

Verification: the pipeline itself. Done when CI is green on `main`, the Docker job passes, both Playwright projects pass, and `v0.1.0` is tagged.

### Milestone 2: setup, login, chart of accounts, first deploy

Goal: the ledger core, the chart of accounts and real auth, released as an image with its deployment guide and tried on the maintainer's laptop (SPEC decision 172).

Usable outcome: from a phone, sign in, build the household's chart of accounts with owners, set provisional opening balances (they are re-dated in milestone 3 when the first imports show the real starting dates), see balances per account with natural signs.

Slices:

1. [x] **Money and dates (core).** `Money` as i64 minor units with the book's minor digits, the currency table (codes and minor digits only: every current ISO 4217 currency with 0 to 3 digits, written by `cargo xtask currencies`, SPEC decision 87), the display and input formats of SPEC 6.10, checked arithmetic; `Date` and half-open periods on `jiff`; "today" from `NAGE_TZ`. Properties: `parse(format(x)) == x`; overflow refused. The float lint is live. SPEC 6.10 but its averages bullet (SPEC decision 89), INV-3 (both halves) and INV-6's Core half; INV-5's Core half arrives with book creation in slices 3 and 5 (SPEC decision 91).
2. [x] **Schema 0002.** `users` (with `username_folded`, the nullable updated and disabled pairs), `sessions`, `accounts` (with `system_key`, `name_folded`, `is_balance_only`, the three kind triggers and both name indexes), `transactions` (origin CHECK with all four values, the date CHECK of SPEC decision 56, `AUTOINCREMENT`), `postings` (amount CHECK, `AUTOINCREMENT`), as in SPEC 7 but without the import, tag and reconciliation columns, which arrive with their milestones, and with SPEC 7's three indexes. Every foreign key `ON DELETE RESTRICT`; every `created_by` and `updated_by` NOT NULL except `users.created_by` (the first admin's) and `users.updated_by` (set with `updated_at` at the first edit; `users.disabled_by` and `deleted_by` are nullable pairs too). The fixture test becomes the migration test from `fixtures/books/v0.1.0.sqlite`. Proves the Schema halves of INV-2, INV-6 (the transaction date), INV-9 (the kind), INV-10 and INV-26, and SPEC decision 56 (SPEC decisions 92 to 94).
3. [x] **Chart of accounts (core).** Roots and system accounts at book creation, found by `system_key`; the starter chart; the naming rules (SPEC decision 95); the user-creating operation before the roots and setup's core half (SPEC decision 96); create, rename (not roots), move within kind with the descendant and depth checks, owner (Assets and Liabilities only), archive (children first, zero balance), unarchive (the parent not archived); full-name resolution; balances by account and by kind as of a date (the end of that day). `nage check` is born with INV-1, 2, 4, 8 to 13 and 26 and SQLite's foreign-key check, and reports "not initialized" on a database with no book row (SPEC decision 97). Property: random trees never violate INV-8 to 11. The sqlx impls of `Money` and `Date` and the whole-second UTC timestamp type arrive here with the first query and stamp that need them (SPEC decision 89). Proves INV-5's Core half (with slice 5), the Core halves of INV-9 to INV-11 and INV-26 and the tree halves of INV-8 and INV-12 (their posting halves and INV-13's arrive with slice 4), and the Check halves of INV-1, 2, 4, 8 to 13 and 26 (SPEC decisions 95 to 98).
4. [x] **Transactions (core, minimal).** Create a balanced transaction with who/when stamps and version 1; refuse unbalanced sets, fewer than two postings, zero amounts and unknown, root and archived accounts (SPEC decision 99). The opening-balance operations (SPEC 6.6, INV-13): Assets and Liabilities only, natural-sign input, nonzero, no default date and none after today; read, create, edit and remove, the edit and the removal naming the version they expect, a stale version refused with what is saved now (slice 7 answers it with 409), a save that changes nothing writing nothing (SPEC decisions 100 and 101); every refusal says what was refused, why and what to do instead (SPEC decision 102). This is the only write path for transactions until milestone 3. Proves the Core halves of INV-1, 2 and 13, the posting halves of INV-8 and INV-12, INV-7 for these writes and INV-26's Core half for transactions (SPEC decisions 99 to 104).
5. [x] **Setup and auth (web).** `/setup` with the fields of W1 (password twice, currency select defaulting to CAD, a large starter-chart tick box, ticked), every problem of a form shown at once, and a page saying Nage is already set up (404) once a user exists (SPEC decision 105); `/login` with one message for every refused sign-in, and `/logout` (POST) (SPEC decision 106); argon2id in a blocking thread with the parameters the binary hands in (SPEC 5.3's; a cheap set in tests), passwords normalized to NFKC, dummy verification for unknown usernames (SPEC decision 107); sessions with the cookie, sliding expiry and hourly `last_seen_at` rule; the Secure rule from `X-Forwarded-Proto` behind the trust-proxy flag (SPEC decision 108); session middleware on every other route with the 303-and-`next` and `HX-Redirect` conventions, the user id in the request log (SPEC decision 109); the Origin check against `Host` and `X-Forwarded-Host`; the body-size limit (SPEC decision 110); the in-memory lockout returning 429 (SPEC decision 111); self-service password change at `/account/password`, the current password first, the other devices signed out (SPEC decision 112); `nage init` (the currency typed), `nage user add` (non-admins) and `nage user reset-password`, both naming the acting admin with `--by` (SPEC decision 93), with flags and a password asked twice at the terminal or `--password-stdin`, and `serve --trust-proxy` (SPEC decision 113); the user and book messages of slices 1 to 3, which setup and these commands show first, reworded to the three parts of SPEC decision 102 (SPEC decision 114). HTTP tests for each rule and the set-up page's phone check, the other pages' with slice 6. Proves INV-27, INV-28 for set-up and sign-in, INV-26's Core half for the user changes and, with slice 3, INV-5's Core half (SPEC decisions 105 to 115).
6. [x] **Base UI.** The layout on Pico CSS plus `app.css` with a phone-first menu: a Menu button that opens Home, Change password, who is signed in and Sign out, the same entries in one row on a computer, every target at least 44×44 CSS px; the set-up page's tick box kept as it is; no htmx attribute yet, so htmx's handling of the 403 and 429 pages moves with 409 and 422 to milestone 3 slice 4 (SPEC 5.4, decisions 110 and 116); one-time messages after a password change, after signing out and after a change overtaken elsewhere, carried by a cookie that holds a fixed code (SPEC decision 117); a page for an unknown address that never prints it, and a person already signed in who opens the sign-in page sent to the home page or to `next` (SPEC decision 118); the home page with the Assets and Liabilities balances at the end of today in the configured zone, parents rolled up with their own entries on an Other line, joint accounts first then grouped by owner, in alphabetical order and natural signs, accounts at zero shown, a net worth line and an empty state in words when the starter chart was declined, every answer but a served asset sent with `Cache-Control: no-store` so that Back after a sign-out shows the sign-in page (SPEC decisions 119 and 120); e2e: a setup project per server that runs `/setup` through the UI and saves the signed-in state, then sign-in and home on both projects, the phone checks of the sign-in, change-password, home, not-found and busy pages, and no CSP violation in either browser with htmx loaded (SPEC decisions 40 and 121). Proves INV-27 for the new pages, INV-28 for the one-time messages and, on the home page, INV-25 and the INV-4 identity behind the net worth line (SPEC decisions 116 to 122).
6a. [x] **Look (web).** The pages' look of Nage's own, chosen by the maintainer on pictures of three throwaway prototypes: navy with yellow marking the one action of a page, rounded panels with a crisp outline, hard-shadowed buttons, a dark palette and a light twin, every colour named once in `app.css` and its contrast recomputed by a test; a top bar on a phone and a side rail on a computer from 48rem, with no script; IBM Plex Sans and Mono vendored beside htmx and served at hashed addresses with their licence text; Pico CSS gone; Nage's mark and the tab and home-screen icons; the menu's Appearance group (Automatic, Light, Dark) posting to `POST /theme`, which keeps the choice in the cookie `nage_theme` and returns to the page in view, and every page's `data-theme` from it; e2e: both appearances, the rail and the phone checks on the new pages (SPEC decisions 28, 46, 116, 117 and 123 to 127).
7. [x] **Accounts (web): the chart.** The list of accounts at `/accounts` (Accounts, Categories and Built in, balances at the end of today, archived ones behind Show archived), the choice page and the create form (Name, Inside, Owner, every problem at once), an account's page at `/accounts/<number>` with the sentence that Nage never deletes an account, the one change form with the page that shows a clash of two saves (Save mine, Keep what is saved), Archive and Unarchive with their confirmations, the built-in accounts' pages (a change of name alone), the menu's Accounts entry and the home page's empty state with its button; every account refusal in the three parts of SPEC decision 102, and the name rules reworded for accounts, users and the book (SPEC decisions 114 and 136); owners shown as pills in six colours; the pattern of a place, with a phone design and a computer design (SPEC decisions 128 to 139). Proven by page snapshots, HTTP tests, and e2e in both chains, with the phone check on every account page in the phone chain.
7a. [x] **Opening balance (web).** Built as SPEC decisions 140 to 149 read: the form on its own page, `/accounts/<number>/opening-balance`, reached from the account's page and not on the create form (decision 140), with its warning text and example, a tick box for less than nothing, Remove with its confirmation (decisions 100 and 143), the three clash pages of the stale save (decisions 101 and 144), a limit of 999,999,999,999.99 for every amount a form takes (decision 142), the reworded sentences (decision 145), two one-time message codes (decision 146), one cookie reader (decision 147), Home's phone check with a 64-character name and the largest amount, and slice 7's seven leftovers (decision 148). The plan before it was built: the opening-balance form with its warning text, its Remove button (SPEC decision 100) and the stale-save screen (SPEC decision 101); the opening balance on the create form (SPEC W2); the opening-balance, amount and date messages of slices 1 to 3 that these forms show, reworded to the three parts of SPEC decision 102, the account messages having been reworded in slice 7 (SPEC decision 136); the forms' amount limit, settled with the home page's roll-up in view, since two opening balances can pass the largest amount the page can show (SPEC decision 120); the home page's phone check with a 64-character account name and a large amount, which these forms first make possible (SPEC decision 121); the cookie readers moved from slice 7; until then no page made a balance, so every figure in the browser read 0.00.
8. [x] **Migrations and seeds.** Built as SPEC decisions 150 to 163 read, with rows 44, 47, 54, 57, 58, 94, 97, 110 and 113 amended: the pre-migration backup of SPEC 5.5, written only when a change waits and the bookkeeping table holds a row, named date first with the last applied migration and the app version, checked before anything is updated, one copy per update step, the older-binary message naming the newest backup that Nage can open (decisions 151 and 152); one operation of nage-core for `serve` and `nage migrate`, taking the data folder's in-use mark and updating all or nothing through `Storage::migrate` (decisions 153 and 155), everything Nage creates there private (decision 154), an empty database file finished by the next `init`, start or `nage migrate`; `nage migrate` with its `--dry-run` (decision 156); `serve` running `check` after the update and before it listens, logging the result, broken rules at ERROR, with a whole-second UTC log line (decisions 97 and 160); the layout of every command's terminal output, chosen by the maintainer from mock-ups of every message: three labelled lines for a refusal or a failure, a sentence with its facts and the next step for a result, colour on the labels only, everyday words, every failure in three parts, and each core refusal's parts kept apart so that the pages' sentences stay byte for byte (decisions 150 and 157 to 159); the migration test over every committed book with the `check` pass and the backup; `xtask seed` writing the household of `fixtures/books/v0.2.0.sqlite` through core operations (decision 161); the Origin check covering QUERY and every extension method (decision 110); the 31 inherited test gaps of the slice's list closed (decisions 162 and 163).
9. [x] **Release and deploy.** Built as SPEC decisions 164 to 199 read: `release.yml` on `v*` tags (the tag's checks in `scripts/release-check.sh`, the image and then the Release page in two jobs, the packed program from `scripts/release-pack.sh`, and a rehearsal of everything but the publishing on a pull request that changes the recipe); `deploy/compose.example.yaml` on the household server's service pattern (section 5); `docs/deploy.md`, the deployment guide for any Docker host, whose shown answers a test keeps equal to the binary's snapshots; CI's docker job also runs the browser's set-up against the image (`scripts/container-e2e.sh`); the report form under `.github/ISSUE_TEMPLATE/`; the starting line's `trust_proxy` field and the help's last lines naming the guide and the form; version 0.2.0. Version 0.2.0 is tried on the maintainer's laptop at the milestone's close, in a session of its own, before the tag, on the final build behind an HTTPS proxy (Caddy with a certificate of its own), from one phone, on a made-up book, where Sign out and then Back is also tried in Safari on the phone, which no test measures, and the scripted part again on the published image after the release (SPEC decisions 119, 121, 172 to 177, 203 and 204); the household server's first deployment is the scope session's question.

After milestone 2 a scope session widened version 1 (SPEC decisions 210 to 243). It moved ten rows of SPEC section 4 and goal setting into version 1, each with its cost, re-ordered this plan, and answered what milestone 2 had left to it: when the household server gets Nage (212), how it gets its HTTPS (213), the second household member's first sign-in (214), a "Report a problem" entry (215) and an Android phone's look (216). A design session followed it, before milestone 3 builds pages (SPEC decisions 130 and 240; its own decisions are 244 to 259, and DESIGN.md holds the result): the map of every place of the widened Nage, drawn coarsely; the main journeys from end to end; Nage's design principles; the pages of milestones 3 to 6 in detail, on pictures, for a phone and for a computer; and a pass over every built page's words that cuts to the least that still says it (the maintainer at the try, SPEC decision 203). Milestone 3's planning came next (SPEC decisions 260 to 270): it checked decision 243's reading by experiment, had the milestone measured, cut its slices and put their order right. A pass over look and feel ends each stage, in milestones 15, 24, 30 and 35, one slice each, which may hold whatever fits one slice (SPEC decision 240).

A test gap an earlier review proved and left open is closed when a slice next rewrites the file that holds its datum; whatever is left then is closed in milestone 25's hardening slice, the first plan's milestone 8 slice 3 (SPEC decisions 163 and 217).

Out of scope: the register, any import, user admin screens, tags, reports beyond the home balances, the balance-only form field.

Verification: property tests for money and trees; HTTP tests for every auth and lockout rule; `nage check` over the seeded chart; e2e on both projects; the migration test from `v0.1.0`; the container e2e setup. Done when `v0.2.0` has been tried on the laptop before the tag, on the final build behind an HTTPS proxy (Caddy with a certificate of its own), from one phone, on a made-up book, and the scripted part again on the published image after the release (SPEC decisions 172, 203 and 204), `nage check` passes against that book, and `fixtures/books/v0.2.0.sqlite` is in the repo.

### Milestone 3: import, rules, register, income vs expense

Goal: the must-nail workflow, end to end, on the household's real bank formats. Nothing is added to the first plan's milestone 3 but the change log's recording and what its schema settles for later milestones (SPEC decisions 217, 218 and 243), the design session's work on the pages already built (SPEC decision 259) and the same name for two people (SPEC decisions 251 and 263). Its planning cut it into sixteen slices, each one build run, and put the order of the first cut right (SPEC decision 268). An independent estimate put the first cut at 12 to 22 slices of milestone 2's average size, most likely 16, where milestone 2 was 11; as cut here, with what this planning added, it comes to about 18, and the maintainer kept it one milestone, knowing that (SPEC decision 262).

Usable outcome: for every household account, build a profile once, import the month's export, watch the rows land categorized by rules or in Uncategorized, fix the rest inline in the register, read the income vs expense report for the month. Transfers stay in Uncategorized until milestone 5 (SPEC decision 34), where both legs net to zero.

Prerequisite: nothing before slice 0. Before slice 2's first push, the maintainer's private deny list and the repository secret that holds it: the guard fails without a list once `fixtures/csv/` holds any file, a hand-written sample included (SPEC decisions 78 and 267). By slice 9 at the latest, an anonymized export of each of the household's formats (section 6), with a note of which accounts each file covers and whether any account is in USD.

Slices, in the order they are built. The size after a slice's name counts in slices of milestone 2's average size (about 9,100 inserted lines, tests and snapshots included); a slice that grows past about twenty-five new tests in one area is cut again at its own contract. A slice that was cut keeps its number and takes a letter, so that a row which names a slice by its number still finds it.

0. [x] **Archiving a used category, and the account pages' words (core, web; size 1.0).** Before any category can take an entry, the zero rule of INV-12 and SPEC 6.2 is narrowed to the accounts under Assets and Liabilities, in the core, in `nage check` and in SPEC 6.2 and 9, so that a used category can be archived with its history kept in every report (SPEC decision 133, the maintainer's ruling at slice 7's pause). With it, the account refusals reworded short, in the form SPEC decision 248 gives a refusal (one line at the top, one under the box), which is built here; the name rules' sentences, which the set-up page and the commands share, change with them. In the same short words the forms no slice had opened: an account's create and change forms, its confirmation pages and the opening balance pages, with the line after each change (SPEC decision 266). From this slice on every built page writes a place as Savings › Emergency fund and none shows a colon; where a pill cannot stand, as in a pick list, the person follows the part that is theirs, only where the owner differs from the part before it, Savings › Emergency fund · Sam, and a joint account stands bare unless the part just before it is a person's, where it is written Joint; the refusal for a colon in a name is worded anew, and a name typed or changed refuses the angle and the middle dot as well (SPEC decisions 265 and 271 to 276, built here). Proves: the narrowed rule in the core and in `nage check`, where a planted account under Assets that is archived and not at zero is still reported and an archived category that holds entries is not; a category that holds entries archives and loses none of them; every account refusal pinned in its fewer words; the forms' texts; a place and a pick list's line as the pages write them.
0a. [x] **The shell and the words (web, in front of this milestone's pages; size 1.4).** The rooms, with the rail on a computer and the bar at a phone's bottom; a room stands on a device once it has a place that device offers, so Home and Accounts from here, Entries on a computer from slice 4 and on a phone from slice 7b, Reports from slice 8a (SPEC decisions 244 and 268). The page behind a person's name (appearance, change password, sign out). The mechanism for two designs: where a page's content differs by device it carries a block for each, the phone's shown first and the computer's from 48rem on, which stays the look's one width rule, with a text of that page for each device (SPEC decision 245). A page's text no longer prints the shell, which is proven once for each device, so a room that joins later rewrites no page's text. How a date is shown (SPEC decision 249). The set-up, sign-in and change-password pages and the pages for a refused request and an unknown address take SPEC decision 248's words, buttons and refusals here, in the form slice 0 gave a refusal (SPEC decisions 259 and 266; DESIGN.md). The other built pages keep their content; each is redone with the slice that opens it. Proves: the rooms that have a place, on a computer's rail and on a phone's bar, and the page behind the name; two designs under the one width rule, with a text for each device; 27 Nov wherever a page shows a date; the reworded pages' texts; no page scrolling sideways on a phone; the browser suite walking the new shell.
1. [x] **Schema 0003 and the change log (schema, core, check; size 1.0).** `import_profiles` (with `config_fingerprint_hash`), `imports` (with `selector_value`, `header`, `config_fingerprint_hash`, the date range and `row_count`, no stored outcome counts), `import_rows` (raw as an array, memo, the outcome CHECK with all seven values), `rules` (priority ascending); `postings` gains `import_row_id`, `fingerprint`, `bank_date`, `expects_mirror`, the two partial unique indexes and an index on `transaction_id` (SPEC decision 99). All foreign keys `ON DELETE RESTRICT`. The schema also settles what later milestones need and builds nothing of them (SPEC decision 243): an import may come from a format without a CSV profile, and a kept row is an array of cells for a CSV row without being tied to one; the outcomes and the origins are final, and a list that grows is a table; every amount means the account's own currency; nothing of the install goes into the book's file. Every CHECK of this migration has a name, so that a later one can change it in two statements and no table is rebuilt for it (SPEC decision 260). After the design session it adds the table that keeps a person's Whose pick, which carries no stamps, and on the book's row the time at which Start here was done (SPEC decisions 246, 247 and 264). The change log is built here, in front of the import engine that is the first to write it (SPEC decisions 218, 243, 261 and 268): a table keyed by the entry's number, with no foreign key to `transactions`, so that a row outlives an import's undo; every write that makes or changes a transaction also writes one row holding the whole transaction as it then stood, with who and when; the update gives every entry already in the book a first row, its state at the update with who last set it and when; `nage check` gains the rule that every transaction's current version is logged, with no exemption for what is older than the log. No page reads the log before milestone 34. The migration stays open until 0.3.0 is released, and slice 1a adds to it. Proves: every table, index and named CHECK, by shape tests; the 0.2.0 book updated all or nothing and passing `nage check`, each of its entries logged in a row the core reads back as that entry; a named CHECK widened inside the outer transaction of SPEC decision 155; each of the core's writes to a transaction leaving its row; `nage check` reporting a planted entry whose current version is not logged.
1a. [x] **The same name for two people (schema, core, check, web; size 0.55).** One person's account may take a name that another person's, or the household's, already has in the same place; one person cannot have two (SPEC decisions 251 and 263). In migration 0003 the unique index on a place and a folded name gives way to two partial ones, with the owner where the account has one and without where it is joint, and no table is rebuilt. The core's rule follows at create, rename and move, and a change of owner, which checks no name today, becomes a name check with a sentence of its own. INV-10 in `nage check` groups by owner. An account that has a person carries that person's name wherever a name alone must say which account is meant, and whatever finds an account by its name refuses a name that two accounts share. Home lists accounts only until slice 8b's tiles, and for the slices between it does not mark a joint account inside a person's group. Built as SPEC decisions 288 to 291 record it. Proves: the rule by owner at create, rename, move and owner change, with the owner change's own sentence; INV-10 by owner in `nage check`, with a planted pair, and the person's name in its lines; a name that two accounts share refused where an account is found by name; a property over a tree that two people change; the 0.2.0 book still updating and passing.
2. **Formats: reading a file (core; size 1.3).** The profile config model with a `version` field; the detection rules of W3 step 1 (encoding per file, delimiter, header, skipped leading and trailing lines, header recorded and checked); columns by header name or index; the date patterns, amount modes and number formats of W3 steps 2 and 3; description composition skipping empty cells; skip filters and the selector evaluated on raw cells before parsing; zero-amount rows filtered; ragged rows and duplicate bank ids as parse errors; the core's operation that saves a format, which slice 3's tests need. The slice opens with a look at the layouts that real banks publish and writes its samples in them, by hand, with made-up content, each under a made-up alias; no file is copied and no layout is invented, and the layouts are chosen among major banks' published ones for the conventions they show, never by which banks a household uses. The household's own formats join them by slice 9, so this slice waits for no hand-over (SPEC decision 267, which amends decisions 22, 23 and 76). Build what the fixtures need first; a convention no fixture exercises (headerless files, semicolons, CR/DR suffixes) is cuttable under 1.1 and lands when a fixture needs it. A golden test per fixture directory (`sample.csv` plus `profile.json` gives `expected.json`, written by `cargo xtask fixture-expected`); property: arbitrary bytes and mutated fixtures never panic. W3. With the first fixture file, the sentences of CLAUDE.md, the README and `fixtures/README.md` that date the deny list are brought in line, and the README and `fixtures/README.md` say that a sample may be hand-written in a published layout and that nothing records which are. Proves: each fixture parsed exactly as its `expected.json`; arbitrary bytes and mutated fixtures never panicking; W3's detection and refusal rules, each by a test; a format saved and read back; the guard green over the fixtures, the deny list in place.
3. **The import engine and undo (core, check; size 1.5).** Fingerprint v1 with its fixed test vectors and the normalization rules (INV-17, INV-18); file-hash idempotency (INV-15); step 5a over live postings and over other imports' rows; transaction creation with the Uncategorized default and the row's memo, where every entry lands until slice 6a brings the rules; no transfer leg and no `expects_mirror` flag exists before milestone 5; the import record inserted first; dry run as a rolled-back transaction; the import's date range over surviving rows; undo under the SPEC decision 32 rule (in this milestone the only blocking condition that can occur is a later import's duplicate row pointing at the undone postings; the confirmation counts transactions changed since import), with a closing row in the change log for each entry it removes (SPEC decision 261). Properties: importing twice creates zero; a superset creates exactly the extras; permuting rows keeps the fingerprint multiset; undo then re-import reproduces the original. `nage check` gains INV-16 and INV-17, the two of INV-15 to 19 that SPEC 9 marks Check, and INV-26 over the new tables that carry stamps (SPEC decision 268). Proves: the four properties; a closing row for every entry an undo removes; `nage check` reporting a planted fault for INV-16, for INV-17 and for a missing stamp.
3a. Moved into slice 1 (SPEC decision 268): the change log, which the import engine is the first to write.
4. **Formats (web; W3's profile wizard, a computer's page; size 1.2).** Upload a sample, detection, the mapping form, number and date options, filters and the selector, a live preview of ten parsed rows via htmx, validation of every row on save with the failing row numbers listed, save; list and edit (name and default account only once the profile has imports; the fingerprint-relevant settings are shown locked, and the core refuses a change to one). The file input stays in the form and is re-posted for each preview; nothing is stored. With these first htmx requests, htmx's response handling is configured to swap 409 and 422 (SPEC 5.4), and whether it swaps the 403 and 429 pages too is settled (SPEC decisions 110 and 116); the two tests that refuse any `hx-` attribute become a list of the pages that must carry none, and a test refuses an htmx trigger with a filter in square brackets, which the content policy of SPEC decision 40 cannot run (SPEC decisions 254 and 268). As a page (SPEC decision 252): a format, set up on one page with what Nage guessed, the first lines as Nage reads them and the settings in a fold; a computer's page, where a phone reads one quiet line that it needs a bigger screen. Entries joins a computer's rooms here. Once this slice is built the maintainer opens a real file on this page to see its first lines as Nage reads them (SPEC decision 267). Proves: a format set up on one page from a fixture's file; each refusal, with the failing lines' numbers; the first htmx requests under the content policy, with 409 and 422 swapped; the pages that must carry no `hx-` attribute, and a trigger with a filter in square brackets refused; a format that has imports locked; on a phone the quiet line and no sideways scroll.
5a. **Import (web, a computer's pages; size 1.4).** The form (profile, account picker limited to active non-root Assets and Liabilities, selector value listed from the file and pre-filled from this account's last import with a warning on change, file), the 10 MiB upload limit, 409 on a known hash, 422 with row errors on a parse abort, the preview with counts, date range and the opening-date warning, and its first new entries with their category, which is Uncategorized for each until slice 6a (SPEC decision 252), confirm by re-posting the file with the preview's SHA-256, summary with derived counts; imports list; the undo button with its confirmation page. The row-by-row detail page is the last part of this slice to build and the first to cut. As pages (SPEC decision 252): the Import page with how far each account reaches, a form of an account and a file, the counts New, Already there and Left out, the import's own page with Undo; a computer's pages. Proves: how far each account reaches; the three counts before anything is saved; a known file and a broken file each refused; a file changed between the preview and the save refused; the import's own page with Undo; in the browser, the way from a format to an import. The try half-way follows this slice.
5b. **The accounts list with Whose (core, web; size 1.1).** The accounts list redone, with the Whose switch and the mark for a missing opening balance (SPEC decisions 246 and 250). When the switch narrows the list, every sum on it follows the pick: a line, its Other line and a heading's total count the picked accounts alone; on Everyone the list shows Home's figures as before (SPEC decision 264, which sets decision 131's one calculation aside for a narrowed list). One pick serves every list and is kept for the person in slice 1's table, no row meaning Everyone. The switch stands over the accounts list, the Import page's accounts and the imports made from this slice on, and over No category and a phone's newest entries once slices 7b and 8b build them. How an account that holds a picked one shows when it is not picked itself, and whether the categories show under a narrowed pick, are settled at this slice's planning, on pictures. Proves: the pick remembered for the person, on another device too; Joint and each person adding up to Everyone, as a property; the mark for a missing opening balance, gone once every account has one; both designs' texts.
6a. **Rules (core, with the import preview's text; size 0.8).** The rules built whole (SPEC decision 268): the engine (conditions, operators, signed amounts, case rules, first match wins, `set_payee`, archived targets disabled); the operations that create, edit, move, enable, disable and delete a rule; applying rules to uncategorized entries, which raises each version and so logs each change; the import's hook, so that from here an imported entry lands with the category a rule gives and slice 5a's preview shows it (SPEC decision 252). Rule targets are limited to income and expense accounts, so no transfer leg exists before milestone 5. From here at least one fixture carries a `rules.json`. Proves: first match wins; each operator; an archived target switching its rule off; applying rules raising and logging each version; a golden of rule application for each fixture that carries a `rules.json`; the preview's text with a rule's category.
6b. **Rules (web, a computer's page; size 0.9).** List in priority order, create, edit, move up and down, enable, disable, delete, apply rules to uncategorized (bumping versions); targets limited to income and expense accounts. The rules half of W6; the match preview waits for milestone 6. A phone reads the quiet line. Proves: the list in its order; the condition form and its refusals; move, switch and delete; apply, with what it changed.
7a. **An account's entries and its page (web; size 1.3).** Register R1: per account, newest first, keyset pagination at 100 rows, the true running balance via a window function, bank date when it differs, filters (date range, text over payee, memo and import description, uncategorized only), a parent's own postings only, phone cards; an opening balance is labelled from its origin, not from stored text, and whether the text filter finds that label is settled here (SPEC decision 100). No status column until milestone 9. As pages (SPEC decisions 249 and 250): on a computer two columns, Out and In, with the account's balance, facts and actions at the side; on a phone the balance and the entries under each day, an amount carrying its sign and a line showing the category's own name (SPEC decision 265), the rare actions behind Change. What a computer's line shows of a category's place is settled here. Proves: the running balance against a sum made by hand; pages of 100; each filter; both designs' texts; the phone's full check of SPEC 10.3.
7b. **The entry's page, the category pick and Undo; No category (core, web; size 1.25).** The category change on a two-posting imported transaction, limited to income and expense accounts, with the version check (INV-7) and the imported-leg lock (the first slice of W8; INV-19): inline in a computer's list, on a phone's list only where a category is missing, and on the entry's own page, which is read-only but for the pick (SPEC decision 250). A category change is followed by Undo (SPEC decision 257), its message carrying a code and the entry's number, as an account's message does. No category, the entries that have none, becomes a place in Entries, with the Whose switch over it (SPEC decision 264); Entries joins a phone's rooms with it, and the import's own page gains its yellow button, which leads there (SPEC decision 252). Proves: a stale pick refused (INV-7); an imported side never changing account or amount (INV-19); Undo reversing one change and no more; No category on each device, narrowed by the switch; a phone offering a pick only where a category is missing; a category that an imported entry uses archived under slice 0's rule.
8a. **Where the money went (core, web; size 1.1).** Income vs expense R2: the current month by default with previous and next links (the full period picker arrives in milestone 10), Income and Expenses trees with rollup and "Other" lines, `Expenses:Uncategorized` first with its banner linking to that account's register for the period, the net line, drill-down to postings, empty trees for an empty period. A golden snapshot of the report model. As a page (SPEC decision 253): largest first on a computer, a look of its own on a phone, a bar drawn without an inline style. Reports joins the rooms here. Proves: the report's model as a golden; an empty month; largest first on a computer and the phone's own look; no inline style.
8b. **Home as tiles, and a phone's Entries room (web; size 1.1).** Home becomes tiles on both devices, with Start here on a computer's first evening, its mark written by the save that completes the last of its four things, whichever that is, and never by Home's read (SPEC decisions 247 and 264). The home page gains SPEC 6.8's count of uncategorized postings with its link, for a period settled here (SPEC decision 119). A phone's Entries room shows what waits and the newest entries, with the Whose switch over them (SPEC decisions 245 and 264). Whether Home stays on the list of pages without htmx is settled here. Proves: the tiles on each device; Start here listing what is left, and gone for good once the four are done; the count of entries without a category; a phone's Home on one screen, with the full check of SPEC 10.3; a phone's Entries room with what waits and the newest entries, narrowed by the switch.
9. **The household's files, the seed and the release (fixtures, xtask, docs; size 1.0).** The household's exports committed as fixtures with `expected.json` (and `rules.json` where useful) after anonymization per section 6, passing the guard; the maintainer copies each into the tree with a command of their own, and they are committed among further hand-written samples, no document, commit or pull request saying which folder is whose; how one joins when a sample already has its layout is settled at this slice's planning; 0.3.0 is not released before they pass (SPEC decision 267). `xtask seed` extended to the household scenario (starter chart, opening balances, two months of fixture imports, rules, inline recategorizations, one name that two people share) for `fixtures/books/v0.3.0.sqlite`; whether the guard decodes a book's TEXT values that are themselves JSON is decided here (SPEC decision 77). And what no slice held (SPEC decision 268): the version 0.3.0, the guide's shown answers for it, and the pins re-resolved (SPEC decision 82). Proves: every format parsed as its `expected.json`, under the guard with the deny list; the committed book equal to a fresh seed, and every committed book updated and passing `nage check`; the guide's answers equal to the binary's; version 0.3.0.
10. Moved to milestone 4 (SPEC decision 217): the opening balance worked out from a later balance (SPEC decision 103).

The try half-way (SPEC decisions 267 and 268). After slice 4 the maintainer opens a real file on the formats page, on the laptop, to see its first lines as Nage reads them; nothing is stored. After slice 5a they start that build on the laptop with a book that is thrown away afterwards, and import the household's real files straight from a folder of their own. Nothing of those files enters the tree, a branch or a session; what comes back is "all in", or a line's number and the kind of fault, and a fault is then fixed with a made-up line that shows the same one.

Small items of milestone 2's deferred list land here too, each with the slice that opens its file (SPEC decision 242): SPEC 5.1's list of tables without stamps and a row for the schema in SPEC 10.3 with slice 1; row 106's limit of 64 characters with slice 0a; `CDPATH=''` in the guard scripts with slice 2; `xtask seed` ending with `VACUUM` and the README's `docker stop` sentence with its start-up exception with slice 9; CLAUDE.md's local e2e rule naming the root `Cargo.toml` with the first slice that changes CLAUDE.md (landed with slice 0).

Out of scope: mirror matching, the review queue, manual-match, the categorize queue with suggestions, rule previews, manual entry, splits, tags, delete and restore beyond undo, any transfer; the import command and the About page (milestone 4); a file for an account kept by its balance alone or for what an account holds (milestones 10 and 26).

Verification: goldens for every fixture; the import and undo properties; the property that Joint and each person add up to Everyone; HTTP tests for the wizard's refusal, for the hash refusal, for the parse abort, for preview-then-commit with a changed file, and for the version check on the inline change; e2e in `chromium-desktop`: build a profile from a fixture, import it, change one category inline, open R2; e2e in `webkit-phone`: the register and a pick where a category is missing. Done when a full month for every household account imports with zero parse errors where the real book lives, the report matches a hand count of one account's statement, and `v0.3.0` runs there; if that place is the household server, this is its first deployment (SPEC decisions 212 and 269).

### Milestone 4: helpers

Goal: the small things the first real months ask for, kept out of milestone 3 so that nothing endangers it (SPEC decision 217).

Usable outcome: an assistant, or a person at a terminal, loads a statement with `nage import` and can undo it; the version line, which ends a computer's rail and a phone's page behind the name, opens the About page; every page is checked on an Android-size phone; an account's opening balance can be worked out from a balance known on a later date.

Slices:

1. **`nage import` and the guide for assistants.** W4's import at the command line through the same core operation: a preview that saves nothing, a confirmation, the summary, the undo; the file by path or from standard input (the image has no shell); every answer in the layout of SPEC decisions 157 to 159; the account named as SPEC decision 263 has it, with its person where it has one, and a name that two accounts share refused in the three lines. A guide file for assistants shipped with the release: preview first, ask before saving, never delete, and that an assistant reads what it is shown on its maker's computers (SPEC decision 219). A large import beside a running server holds the one writer for seconds; what a page answers meanwhile is settled here.
2. **About.** The version line and the About page: the version, the guide, Report a problem (the form of SPEC decision 184, opened in the browser; Nage sends nothing), the licence and the way to the source; the packed README's links, which lead nowhere outside the repository (SPEC decisions 215 and 242). After the design session the version line ends a computer's rail and, on a phone, the page behind a person's name (SPEC decision 244).
3. **A Chromium phone chain.** A third chain in the browser suite, a phone of an Android's size on Chromium, running the phone checks; `lib/phone.ts` and what a closed `details` element hides in WebKit (first met on the menu, which milestone 3's slice 0a took away; no page has one now); a build cache for the docker job weighed with it (SPEC decisions 216 and 242). The maintainer looks once at the pages on a real Android phone at this milestone's try.
4. **Opening balance from a later balance.** The first plan's milestone 3 slice 10: Nage works an account's opening balance out from a balance the household knows on a later date (SPEC decision 103), in a shape settled at this milestone's planning; not for balance-only accounts.

Out of scope: the keyed door (milestone 35); any transfer.

Verification: the command's transcripts as snapshots of every state; the same import through the page and through the command leaves equal books; the phone checks green in three chains. Done when a statement is loaded on the server through `nage import` by an assistant following the guide, the look on a real Android phone is recorded, and `v0.4.0` is deployed.

### Milestone 5: transfers and the review queue

Goal: transfers between any two imported household accounts, in any import order, produce one transaction; the review queue catches what the rules cannot decide. This is the first plan's milestone 5 without the parts that need a hand-typed entry, which come with milestone 6 (SPEC decision 217).

Usable outcome: the card payment, the savings transfer and a member-to-member e-transfer each show once and never as income or expense; near-duplicates are confirmed in one place; the restriction of decision 34 is lifted.

Slices:

1. **Schema.** `review_items` with `import_id`, `created_by` and the full resolution set. After the design session: a sleeping state for a question (SPEC decision 256).
2. **Matching (core).** Mirror match (step 5b) with the four-day window, the tie rule, the reconciled-leaves-bank-date-empty rule and the auto-resolution of open items; near-duplicate detection (5d) on transaction dates with the overlapping-range rule; rows held with outcome `review`; resolutions under the final-outcome rule (INV-21), Keep both re-running 5a; the unmatched-transfer sweep inside the import transaction with the window-containment rule; undo's unlink of matched rows and its reference checks; `nage check` INV-16, 20 and 21. Scenario matrix: both import orders, a rule on neither, one or both sides, offsets of 0 to 5 days, equal and unequal amounts, member-to-member, a pending row that settles under a new description. Manual-match candidates (5c), Link and the scenario of a manual entry that later imports come with milestone 6.
3. **Transfer attach rule and merge (core and web).** The rule of W9 on every path that exists (import rule, apply rules, inline pick), the confirmation dialog for the interactive path, the merge with its preconditions and its ordered steps, the flag-clearing rule of W8 for an inline pick; rule targets and category pickers opened to Assets and Liabilities. The suggestion, accept-many and edit paths join in milestone 6.
4. **Review queue (web).** The page from W5 with its near-duplicate and unmatched-transfer kinds and their actions (Recategorize through the inline pick until the edit page exists); counts on the home page and in the import summary. As pages (SPEC decision 256): one question an item with both sides, on a phone as cards; Same one and Keep both; a waiting transfer's Still coming, which puts it to sleep until the other account's next file, in place of Leave.
5. **Pickers.** Transfer pickers list every household account grouped by owner; owner labels throughout.

Out of scope: reconciliation; any hand-typed entry.

Verification: the scenario matrix as integration tests with `nage check` after every step; HTTP 409 on resolving twice; e2e: import two overlapping fixtures in both orders and watch the queue reach zero. Done when a month of the household's real transfers nets out with no duplicate on the server and `v0.5.0` is deployed.

### Milestone 6: manual entry, editing, categorize queue, tags

Goal: everything a person types by hand, and the fast path for categorizing. This is the first plan's milestone 4, with the hand-typed parts of its milestone 5 (SPEC decision 217).

Usable outcome: a cash expense entered from a phone in under 20 seconds; a receipt split across two categories; a wrong import fixed, or deleted and restored; the categorize queue cleared with suggestions and one-click rules; tags on trips and projects; a hand-entered row recognised when its bank line arrives. The second household member first signs in to the real book (SPEC decision 214).

Slices:

1. **Schema.** `tags`, `transaction_tags` (cascading).
2. **Transactions (core, full).** Create with N postings from the quick-entry shapes (Expense, Income, Transfer) and splits; edit date, payee, memo and counter postings; the opening-balance and balance-update rules of W8; imported-leg immutability (INV-19); soft delete and restore with the archived-account refusal (INV-25), adopting or revising the opening balance's removal (SPEC decision 100) and refusing to restore a removed opening balance while its account has a live one (INV-13); step 5a's `skipped_deleted` path with its test; payee autocomplete; the suggestion query by normalized payee; rule from a transaction with the `normalized payee equals` operator. Properties: random balanced transactions round-trip; unbalanced sets refused; restore returns the pre-delete values. Undo's confirmation now also counts tagged and deleted transactions.
3. **Quick entry and splits (web).** The type switch, payee autocomplete, the split editor with the remaining amount, server-side validation; the transaction edit page with the stale-save screen of SPEC decision 101; delete, the Deleted view, restore. W7, W8. As pages (SPEC decisions 255 and 257): on a phone the amount first, the shops used lately to tap, three buttons for the day, back with a line and Undo; on a computer the form stays for the next entry; the shop box completes as one types.
4. **Categorize queue (web).** Across accounts, newest first, filters by account and owner; a suggestion per row; accept, pick, split, accept and make a rule, skip; one button that accepts every suggestion in view (in place of W6's bulk accept); the rule match preview; the tag action of rules. The queue half of W6. As pages (SPEC decision 254): on a phone one entry at a time; on a computer a line an entry and a tick, Always, for the rule; the browser's own keys.
5. **Tags (web).** Create inline from forms, the tags page, delete with the count confirmation that also edits rules; filters in R1 and R2. W13. Tags live in Entries, and the tags' page is a computer's (SPEC decisions 244 and 245).
6. **Hand-typed entries and transfers (core and web).** What the first plan's milestone 5 needed a typed entry for: manual-match candidates (5c) and stale ones, Link, the review queue's manual-match kind; a transfer entered by hand; the transfer attach rule on a suggestion, the accepting of many and an edit, with W8's flag-clearing rule on the edit form and Recategorize opening the transaction; undo's unlink of linked rows; the scenario of a manual entry that later imports.

Out of scope: reconciliation; shops (milestone 7).

Verification: the properties above; HTTP tests for 422 on unbalanced splits, 409 on stale versions and 422 on editing an imported leg; `nage check` INV-25; e2e in `webkit-phone`: quick entry, a split, three rows categorized, a rule made. Done when a household member clears the queue from a phone without instructions and `v0.6.0` is deployed.

### Milestone 7: shops and the comforts

Goal: a shop as a thing of its own, and the comforts that make a month's sorting quick at a computer (SPEC decisions 220 and 221).

Usable outcome: every bank spelling of a shop under one name, with the shop's page; a shop marked mixed, whose purchases always wait to be sorted or split; a month sorted with the keyboard; many entries changed at once; a change undone from its message.

Holds:

- **Shops.** The shop and its spellings (W6's normalized payee is a spelling's key; the payee text of milestones 3 to 6 is carried over), rename and merge, the shop's page with its totals and categories, the mixed mark that keeps rules from sorting; rules and the queue's suggestions read the shop.
- **Comforts.** Keys in the sorting queue (move, accept, open the category list); several entries ticked and changed at once; a sum typed in an amount box; lists that start with what was used lately; "another like this" on an entry and on an account; Undo on the message right after a change. After the design session (SPEC decisions 250, 254, 255 and 257): the queue already works with the browser's own keys, so this milestone adds only what they lack; Undo here is the Undo of many at once; "another like this" on an account is Copy account; the category and tags boxes may complete as one types here.

Settled at its planning: how a spelling joins a shop (by itself, offered, or by hand); what the Undo of many covers (SPEC decision 257).

Size L. Done when a month of real entries is sorted at a computer without the mouse and `v0.7.0` is deployed.

### Milestone 8: more ways in

Goal: bank files beyond CSV, and a month's files in one go (SPEC decision 222).

Usable outcome: an OFX, QFX or QIF file imports like a CSV export, through the same pipeline after parsing; a month's files are dropped on the page together and each goes to its account.

Holds: the three parsers, each with fixtures anonymized as section 6 reads; an import without a CSV profile (SPEC decision 243); several files in one upload, each matched to its account by profile, by selector or by a question; files dropped on the page.

Settled at its planning: which formats are built from a household bank's files and which from public samples alone.

Size M. Done when a month's files for every household account are imported in one upload on the server and `v0.8.0` is deployed.

### Milestone 9: reconciliation

Goal: each account proven against its statement, and reconciled postings locked. This is the first plan's milestone 6 (SPEC decision 217).

Usable outcome: enter a statement date and balance, tick rows until the difference is zero, complete; the register shows what is reconciled; a missed or doubled import shows up as its exact amount.

Slices:

1. **Schema.** `reconciliations` with `completed_hash`; `postings.reconciliation_id`.
2. **Reconciliation (core).** Start (one in progress per account), tick, untick, complete only at zero, abandon (and abandon after reopen returning to completed), reopen the latest completed; the effective date; locks on amount, account, dates and delete (INV-22); auto-untick on edit or delete of a ticked posting; statement equality (INV-23); ordering (INV-24); undo and merge refusing reconciled postings; `nage check` for all three. Property: after each completion the reconciled sum equals the statement balance.
3. **Reconcile page (web).** The candidate list with checkboxes, the live difference via htmx, complete and abandon, reopen on the account page; the status column and lock badges in the register; edit forms respect the locks.
4. **The month as a checklist (web).** On Home: the accounts loaded this month, the entries to sort, the accounts to check against their statements (SPEC decision 223).

Verification: scenario tests with a seeded account and three statements, plus one deliberately missing and one deliberately doubled posting; HTTP 422 on editing a locked leg and on completing at a nonzero difference; e2e in `webkit-phone`. Done when every household account reconciles to its latest statement on the server and `v0.9.0` is deployed.

### Milestone 10: balance sheet, trends, balance-only accounts

Goal: the rest of the reporting, and the accounts that only have a balance. This is the first plan's milestone 7 (SPEC decision 217).

Usable outcome: net worth at any date with the identity line; twelve months of category trends with a chart; retirement, house and mortgage balances kept current from statements.

Slices:

1. **Balance-only accounts (core and web).** The flag's field on the account form; the update action in natural sign posting the difference to Valuation Changes (W11, INV-14); the origin flip on edit.
2. **Balance sheet R3 (core and web).** Assets, Liabilities, net worth, the Equity section with the other-equity line, the identity footer that fails loudly; a golden; the identities of SPEC 10.2 as tests.
3. **Trends R4 (core and web).** The monthly model by top-level category, expandable, totals, tag filter; the server-rendered SVG chart; cells link to R2; a golden of the model and a snapshot of the SVG; the uncategorized banner.
4. **Report navigation.** The shared period picker (month, quarter, year, custom) and as-of picker; links between R1, R2, R3 and R4.
5. **Net worth as a picture (web).** Net worth over the years as a chart, split into cash, investments, property and debts (SPEC decision 223).

Out of scope: limits (milestone 18); holdings and prices (milestone 26).

Verification: goldens; the cross-report identities over the seeded book and every scenario database; e2e: each report at phone width with no page-level horizontal scroll. Done when the household's net worth on the server matches a hand sum of the statements and `v0.10.0` is deployed.

### Milestone 11: looking back

Goal: the views a household looks back with (SPEC decision 223).

Usable outcome: the year on one page (earned, spent by category, kept, net worth then and now, against the year before); a month against the one before, the same month a year earlier and the average, with the largest movers named; income kept and earned by source and by person over a year; spending per person; every report split into essentials and extras; charts by category and by month.

Holds: the essential or extra mark on a category; each report's model with a golden, and the identities of SPEC 10.2 extended to them; the charts drawn on the server, as R4's.

Size L. Done when the months the household has entered read the same in these views as in R2 and R3, and `v0.11.0` is deployed.

### Milestone 12: finding and marking

Goal: find any entry, and mark what a household wants to see together (SPEC decision 223).

Usable outcome: one search over every account (a shop, an amount, a word of a note, a tag); a tax-year page that totals the categories a person marked, to print, with no tax rule in it; a project's page, a tag grown into a thing with its total and its dates (its limit comes with milestone 18); a note on a month, shown beside that month in every report.

Settled at its planning: when a book's tax year starts.

Size M. Done when `v0.12.0` is deployed.

### Milestone 13: an account in another currency

Goal: an account kept in a currency other than the book's (SPEC decision 224).

Usable outcome: such an account is created with its currency; its bank files import in that currency; its list, its running balance and its statement check read in that currency, with the book's figure beside each entry; net worth counts it at a rate a person typed or loaded from a file.

Holds: the second figure on such an account's entries, and a type that keeps two currencies from being added; the dated rates, typed or from a file (the table milestone 26 uses again for prices); INV-5, INV-19, INV-22 and INV-23 reworded in SPEC; `nage check` for the new rules.

Settled at its planning: the build as SPEC decision 224 intends it, or another; how a conversion rounds (SPEC 6.10 rounds nothing today); what an amount too small to convert becomes.

Size L. Done when a fixture account in another currency imports and reconciles in every scenario and `v0.13.0` is deployed.

### Milestone 14: converting between the two

Goal: money moved between the book's currency and another, and every report right across both (SPEC decision 224).

Usable outcome: a conversion shows once, as a transfer with its two amounts, in either import order; the account is revalued at a new rate and the difference lands in valuation changes; every report, R1 to R4 and milestone 11's, counts the book's currency.

Holds: a matching rule for two legs that never have equal amounts (a tolerance, or the review queue); the revalue action; the reports' identities over a seeded book that holds such an account.

Size L. Done when `v0.14.0` is deployed.

### Milestone 15: keeping it safe

Goal: what guards a real book and lets a household run Nage without a terminal. This is the first plan's milestone 8 slices 1 and 2, brought forward (SPEC decision 225), and the last of the books.

Usable outcome: users managed from the UI, a backup button, a backup made by itself each night, exports, `check` from Settings.

Slices:

1. **Users and self-service (web).** Admin list, add, reset password (revoking sessions), deactivate, reactivate, admin toggle with the last-admin rule; own display name (the password change exists since milestone 2); whether a deactivated user's sign-in says so (SPEC decision 106), whether a "sign out everywhere" button is wanted (SPEC decision 112), whether an admin may reset a deactivated user's password (SPEC decision 112), whether a username stays locked after repeated wrong passwords until an admin opens it (SPEC decision 111) and whether an admin's reset makes the person choose a new password at their next sign-in (SPEC decision 112) are settled here. The rest of W14.
2. **Settings (web).** Book name; the currency shown read-only; run `check` and show the result; download a backup; CSV export; JSON export; `nage backup` and `nage export` on the command line. W15.
3. **A backup each night.** Nage writes a backup by itself, keeps the newest few and says on Settings when the last one was made; a notice for admins when the start's check finds broken rules.
4. **The first pass over look and feel** (SPEC decision 240).

Verification: HTTP tests for every admin rule; the backup file passes `check`; the export identities from SPEC 10.2. Done when a backup made by itself on the server is restored into a scratch data directory and passes `check`, and `v0.15.0` is deployed.

### Milestone 16: repeating entries

The plans begin here (SPEC decision 210): no milestone from 16 on is planned before the books are in real use.

Goal: a payment or a pay that comes back, as a thing of its own (SPEC decision 226).

Usable outcome: a repeating entry with its amount, its day and its rhythm; on an account loaded from bank files it is expected until an import brings it, then recognised, sorted and given the bank's amount; on an account with no bank file it is written on its day; skip one, change one, change from now on, stop.

Holds: the schedule and its occurrences; the match of an expected entry at import (the row's outcome stays `created` and the link is kept on the repeating entry's side, SPEC decision 243); no new `origin`; `nage check` for the new rules.

Settled at its planning: the rhythms offered; how far the bank's amount and day may differ and still be recognised.

Size L. Done when `v0.16.0` is deployed.

### Milestone 17: what's coming

Goal: Nage finds what repeats and says what is due (SPEC decision 226).

Usable outcome: entries that come back monthly or yearly are found and offered as repeating entries, each with its yearly cost; a rise or a new one is said; Home shows bills and pay coming up; renewals and other dates a person enters show ahead of time.

Size M. Done when `v0.17.0` is deployed.

### Milestone 18: limits and bars

Goal: a limit per category, and what is left to spend (SPEC decision 227).

Usable outcome: limits for the categories a person chooses, bars that fill through the month, and one figure for what is left to spend this month, from pay expected and bills still to come (what a goal sets aside joins in milestone 20); a project's limit.

Settled at its planning: what becomes of an unused or overspent limit at the month's end; whether a limit covers a parent category.

Size M. Done when `v0.18.0` is deployed.

### Milestone 19: the balance ahead

Goal: an account's coming weeks (SPEC decisions 223 and 228).

Usable outcome: an account's balance over the coming weeks, from what repeats and what is known to come, with its lowest point named; a calendar of a month's money: what came in, what went out, what is due.

Size M. Done when `v0.19.0` is deployed.

### Milestone 20: goals

Goal: goals that own their share of an account (SPEC decision 229).

Usable outcome: a goal with a target and a date (a saving, a big purchase, an education, a cushion in months of usual spending); money set aside for it inside an account, the rest free; what each goal needs a month and whether it is on its way; what is left to spend and the balance ahead respect what is set aside.

Settled at its planning: whether a share is a figure beside the account or entries of its own; a goal over several accounts.

Size L. Done when `v0.20.0` is deployed.

### Milestone 21: loans

Goal: a loan that knows its interest (SPEC decision 230).

Usable outcome: a loan with its rate and term; each payment split into interest and what is paid off, also when it comes from a bank file; the day the loan ends and what paying more does; with several debts, the order that costs the least interest and the day a household is free of them; at a mortgage's renewal, rates and terms compared.

Settled at its planning: how an imported payment is split (a rule's action, or a step after the import); interest that compounds half-yearly, counted in whole numbers.

Size L. Done when `v0.21.0` is deployed.

### Milestone 22: money owed back

Goal: one list of money owed back (SPEC decision 231).

Usable outcome: an entry marked "to be paid back by" a person, another user included; what is open per person; ticked off when the money arrives. No running balance between household members and no settling up.

Size M. Done when `v0.22.0` is deployed.

### Milestone 23: the long view

Goal: the years ahead, as an estimate a person can check (SPEC decision 232).

Usable outcome: when to stop working and what to spend a year go in; three lines come out, cautious, expected and hopeful, with the age the money lasts to, from assumptions the page shows; a net worth target with the line toward it; the words "An estimate, not advice."

Holds: growth and rising prices compounded in whole numbers (INV-3). Milestone 30 lets the long view take sheltered room and worked-out tax.

Size M. Done when `v0.23.0` is deployed.

### Milestone 24: the plan

Goal: the plan as one thing a household can look at and try changes on (SPEC decisions 233 and 240).

Usable outcome: what if, a change tried without saving it, shown beside the plan as it stands; one plan page with every goal, debt and limit on a timeline; a yearly check-up; an insurance check, a rough figure to take to an adviser. The second pass over look and feel.

Size L. Done when `v0.24.0` is deployed.

### Milestone 25: hardening, performance, 1.0

Goal: everything needed to run Nage unattended for years, then the release. This is the first plan's milestone 8 slices 3 to 6 (SPEC decision 225).

Usable outcome: the performance budget met at 100k postings; v1.0.0 on the server.

Slices:

1. **Hardening.** A pass over every mutating route for the Origin check, the body limits and the stamps (INV-26, INV-28); session cleanup verified; an exposure review with every listener and header documented; the dependency advisory issues triaged; a page for a known address asked with a method it does not take (405), and what a sign-in made while already signed in does with the earlier session (SPEC decision 118); a change-password form sent twice whose second send arrives after the first was saved, which is refused as a wrong current password and counts toward the pause although the person typed the password that was right when the form was opened, and the closed set-up page, which shows a waiting one-time message in the words for someone not signed in to a person who is signed in (SPEC decision 117); a log line naming why a form was refused (SPEC decision 178); a real proxy in front of the container in CI (put off at milestone 2 slice 9). Also here, from milestone 2's deferred list (SPEC decision 242): scanners and an SBOM for the image, and the notices inside it; hardening of the example Compose file; the colour test without a terminal; a structural check that only the binary reads the environment; the advisories workflow's issue step; sqlx-cli's own advisories; `posixrules` taken as a zone; a username spelled longer than 64 characters, which a pause gives away; a sign-in address naming `next` twice; an npm advisory check; the image's own signed proof (SPEC decision 170); the test gaps still open (SPEC decision 163).
2. **Performance.** `xtask seed --large` for a 100k-posting book; measurements of the register, R2, R3, R4 and a 5k-row import against the SPEC 10.1 budgets; indexes as needed; the CI performance job that records every run and enforces the regression threshold after 1.0. `[profile.release]` and the allocator are weighed here.
3. **Migration suite.** Migration tests from every `fixtures/books/v0.N.0.sqlite`; the pre-migration backup and the older-binary refusal verified end to end.
4. **Docs and release.** README complete; a short user guide (the first evening, the monthly routine); `docs/deploy.md` final; `v0.25.0` deployed; the release checklist from SPEC 10.5 run on the server by the maintainer and a second household member; then `v1.0.0` tagged from `main`. CLAUDE.md's sentence on the version (`0.N.0` per milestone) is reworded here for `1.N.0`.

Verification: the migration suite; the performance job; the hardening pass's HTTP tests. Done when the SPEC 10.5 checklist is signed off and `v1.0.0` runs on the server.

### Milestone 26: funds and shares

What you own begins here; milestones 26 to 35 are released as 1.1.0 to 1.10.0 (SPEC decision 210).

Goal: what an investment account holds (SPEC decision 234).

Usable outcome: each fund and share with its units, its price and its worth; what was put in against what it grew; prices typed or loaded from a file.

Before its planning: the research on fetched prices (which lists carry which funds and shares, what a fetch tells a stranger, how it fails), brought to the maintainer for the decision; a fetch amends SPEC 5.3's last line.

Holds: units and prices in exact whole-number arithmetic; the dated table of milestone 13, used for prices; holdings on the balance-only accounts of SPEC 6.7, whose typed balance becomes the sum of what they hold.

Size L. Done when `v1.1.0` is deployed.

### Milestone 27: more on holdings

Goal: what the holdings are made of and what they paid (SPEC decision 234).

Usable outcome: the split by kind over every account, against a mix a person aims for; what the holdings paid by month and by year, reinvested payouts counted.

Size M. Done when `v1.2.0` is deployed.

### Milestone 28: sheltered accounts

Goal: tax-sheltered accounts under Canada's rules (SPEC decision 235).

Usable outcome: an account of a sheltered kind (TFSA, RRSP, RESP) shows what was put in this year, the room left and the grant, under the rules of the year; each figure names the year whose rules it used; a typed figure stands in when Nage is behind.

Begins with: research from the official pages, and tests built on their published examples.

Holds: the rules as dated tables shipped with a release; from this milestone on, a release before each January that carries the new year's tables (section 4).

Size L. Done when `v1.3.0` is deployed.

### Milestone 29: income tax, federal

Goal: Canada's federal income tax worked out (SPEC decision 236).

Usable outcome: an estimate of the federal tax on pay and on withdrawals, from dated tables of brackets and credits, each figure naming its year.

Size L. Done when `v1.4.0` is deployed.

### Milestone 30: income tax, the provinces

Goal: every province and territory, and the plans that wait on tax (SPEC decisions 232 and 236).

Usable outcome: every province's and territory's tax in one release, never one before the others; which sheltered account a year's savings do the most good in; the long view takes sheltered room and worked-out tax. The third pass over look and feel.

Size L. Done when `v1.5.0` is deployed.

### Milestone 31: one sign-in

The household and the door begin here (SPEC decision 210).

Goal: the sign-in belongs to the install, not to a book (SPEC decision 237).

Usable outcome: nothing a person sees changes. Users, sessions and what belongs to a person live in a file of the install; the existing book stays where it is and keeps a copy of its people for its stamps; the pre-migration backup covers both files.

Settled at its planning: the build as SPEC decision 237 intends it, or another; what a write across the two files leaves when it is cut off.

Size L. Done when the server's book has gone through the move with `check` passing before and after, and `v1.6.0` is deployed.

### Milestone 32: more books

Goal: several books in one Nage, under the one sign-in (SPEC decisions 221 and 237; 244 for where they are switched).

Usable outcome: books switched on the page behind a person's name; an admin says who opens which; each book a file that can be copied, moved or removed alone; a practice book of made-up entries.

Size L. Done when `v1.7.0` is deployed.

### Milestone 33: people

Goal: what belongs to a person (SPEC decision 238).

Usable outcome: a look-only user; a second step at sign-in that a user may turn on; a colour of one's own; the appearance kept per user on every device; an order of one's own for accounts and categories.

Settled at its planning: how the second step's secret is kept (it amends SPEC 5.3); what a look-only user may still change (their own password, their own look).

Size L. Done when `v1.8.0` is deployed.

### Milestone 34: Home and history

Goal: what happened, and Home as each person wants it (SPEC decisions 218 and 221).

Usable outcome: an entry's History, who changed what and when, from the log kept since milestone 3, where an entry older than the log starts with its state at the update to 0.3.0 and a removed entry ends with its closing line (SPEC decision 261); what changed since a person last looked; Home arranged by each user.

Size L. Done when `v1.9.0` is deployed.

### Milestone 35: the door

Goal: a household's own assistant works in Nage from anywhere on the home network (SPEC decision 219).

Usable outcome: a keyed door over the Model Context Protocol, through which an assistant reads and adds under a user of its own, each action a core operation the pages call; keys made and withdrawn on Settings; the guide for assistants extended. The fourth pass over look and feel.

Settled at its planning: what a key may do; the limits on a key; what of the door is promised to stay.

Size L. Done when `v1.10.0` is deployed.

## 4. Cross-cutting tracks

- **Phone first.** The pages SPEC 10.3 names are built at phone width first and pass the full check in `webkit-phone`, and from milestone 4 in the Chromium phone chain (SPEC decision 216), within the same slice; every other screen must only avoid page-level horizontal scroll, with wide tables in a scroll wrapper. What a phone is for and what a computer is for is SPEC goal G6 (SPEC decision 239).
- **`nage check` grows every milestone.** A milestone that introduces a Check-marked invariant adds its query, its corruption test and, from milestone 15, its line in the Settings output.
- **Migration fixtures.** Each milestone PR adds its seeded database under `fixtures/books/`, generated by `xtask seed` through core operations and scanned by the fixture guard. From milestone 3 the seed is the household scenario: the starter chart, opening balances, two months of fixture imports, rules, inline recategorizations; later milestones add their own objects (transfers in 5, manual entries and tags in 6, reconciliations in 9, balance updates in 10, and so on).
- **A pass over look and feel ends each stage**, in milestones 15, 24, 30 and 35 (SPEC decision 240).
- **The re-pin at each milestone** (SPEC decision 82) also looks at sqlx's upstream bug 4434 until it is closed (SPEC decision 242).
- **Rules that change every year.** From milestone 28 a release before each January carries the new year's tables for sheltered accounts, and from milestone 29 for income tax, drawn from the official pages and tested on their published examples (SPEC decisions 235 and 236).
- **The first plan's numbers.** Rows 1 to 209 of SPEC section 2 and comments in the code name milestones by the first plan's numbers. SPEC decision 217 holds the key; a file is renumbered when it is next changed for another reason, or at a milestone's record pass.
- **Scenario databases.** Integration tests build their books through core operations only, never through raw SQL, so every scenario is also a `nage check` subject.
- **Real-data feedback.** Each deploy is followed by a short note from the maintainer: what broke, what was awkward on the phone, which bank row parsed wrong. A regression goes through the fix lane; everything else becomes the next milestone's first slice.
- **Docs.** `docs/deploy.md` and the README change in the milestone that changes what they describe, never in a catch-up pass.

## 5. Deployment on the household server

The repository ships a generic guide and an example Compose file. The host-specific steps (folders, the backup script's database line, the uptime monitor, the health script's count, the tailnet policy, the serve command, the runbook pages) live in the server's own runbook vault and are run by the maintainer from there. Nothing in this repo names an address, a host name or a script path on that machine.

What the repo provides:

- `deploy/compose.example.yaml` (as built, SPEC decision 191): `image` pinned to an exact version, `container_name`, `restart: unless-stopped`, `user: "1000:1000"`, `TZ` (the placeholder `Etc/UTC`), `NAGE_TRUST_PROXY` as the quoted `"true"`, one published port (`127.0.0.1:8787:8787`, which keeps Nage to the machine, with the line that opens it to the home network in a comment; SPEC decision 201), the data directory as a long-form bind with `create_host_path: false`, and the image's own health check; no `NAGE_DATA_DIR`, `NAGE_BIND` or `NAGE_TZ`, which the image sets or `TZ` replaces.
- `docs/deploy.md` (as written, SPEC decisions 179 to 187): the tasks in the order of a first evening, each its commands with what Nage answers and one line (what you need, the first start with `nage init` at the terminal before the port is published, HTTPS in front with the rule and then Tailscale Serve, Caddy and nginx, another user, a reset password, a safe copy without stopping or stop-copy-start, an update, going back to a copy, when something is wrong, reporting a problem), then look-up tables of every setting, the data folder's files, the log's lines and every command; keep the newest two copies in `backups/`.
- The server's first deployment comes with 0.3.0 or with a later version, as the maintainer chooses (SPEC decisions 212 and 269).

What the maintainer does on the host, following the server's add-a-service checklist: the folders, the Compose project, the start, the backup script's database line, the uptime monitor on `/health`, the health script's container count, the tailnet policy line for the second member, the serve command for HTTPS, and the runbook pages. They are first done with the version the server starts on, 0.3.0 at the earliest (SPEC decisions 212 and 269); after that, an image bump per milestone. HTTPS on the server stays as SPEC 5.2 has it (SPEC decision 213).

## 6. Fixture intake and anonymization

Layout: `fixtures/csv/<alias>-<kind>/` (a neutral alias, never the bank's name; SPEC decision 76) with `sample.csv` (the anonymized export), `profile.json` (the profile that parses it), `expected.json` and an optional `rules.json`. `expected.json` is versioned and holds, per selector value (or a single entry for single-account files), the surviving rows as date, amount in minor units, description, payee, memo and bank id, plus the expected outcome counts of a first import; it is written from the parser's output by `cargo xtask fixture-expected` (milestone 3 slice 2) and reviewed in `git diff` (SPEC decision 76; the schema is in `fixtures/README.md`).

Checklist for each export before it enters the repo:

- Keep verbatim: header rows and their spelling, column order, delimiter, quoting, encoding and BOM, line endings, date format, sign conventions, number formatting, trailer or summary lines, blank rows, pending rows if the bank exports them, and a few descriptions with accents, commas and quotes.
- Replace: account numbers, cheque and reference numbers, card digits and bank ids with numbers of the same length that start with `999`; names and e-transfer counterparties with generic ones. Descriptions become generic but keep their shape; an e-transfer line stays an e-transfer line.
- Amounts may be altered; keep signs, magnitudes and any running-balance column arithmetically consistent.
- Include at least: a transfer pair visible from both accounts; two rows with the same amount and date and different descriptions; a refund; a month boundary; for a multi-account export, rows from at least two accounts, and any USD rows the bank emits, which the profile must filter.
- Never commit a real export. The maintainer anonymizes a copy outside the repository and hands over only that (SPEC decision 76); the anonymized fixture is committed in the milestone 3 PR, by slice 9 at the latest. The guard from milestone 1 fails on long digit runs without the prefix and on the deny list of real tokens kept in an Actions secret, which becomes mandatory with the first committed fixture; it scans the seeded databases too.
- Samples in real layouts stand beside the household's (SPEC decision 267): files written by hand in layouts that banks publish, with made-up content, each under a made-up alias; no file is copied from anywhere and no layout is invented, and a layout is chosen among major banks' published ones for the conventions it shows, never by which banks a household uses. Milestone 3 slice 2 builds on them, so the first committed fixture, and with it the deny list, comes with that slice. No document, commit or pull request says which folder is a household's and which is not, and the household's are committed among further hand-written samples. 0.3.0 is not released before the household's own pass.

## 7. Risks and how the plan handles them

| Risk | Handling |
|------|----------|
| Bank formats stranger than expected (headerless files, summary trailers, multi-account exports, USD columns) | Samples in layouts that real banks publish from milestone 3 slice 2; the household's real files looked at after slice 4 and tried on the laptop after slice 5a; their anonymized copies committed by slice 9 and passing before 0.3.0 is released (SPEC decisions 267 and 268); filters and the selector evaluated before parsing; a golden test per fixture directory; the parser never panics |
| Two members writing at once on SQLite | The single writer connection with `BEGIN IMMEDIATE`, the busy timeout, the 503 page and 409 on stale versions: the single writer and the 503 page from milestone 1 slice 3, the rest from milestone 2 or 3; measured in milestone 25 |
| The Origin check failing behind the proxy on deploy day | The rule compares host and port against `Host` or `X-Forwarded-Host`; the guide gives the rule and three proxies (Caddy, tried at each release, nginx and Tailscale Serve), the starting line's `trust_proxy` field shows what Nage believes, and the check is made at the try on the laptop before `v0.2.0` is tagged (SPEC decisions 172, 178, 182, 203 and 204); the fix lane |
| htmx under a strict CSP | Headers and the htmx meta config set in milestone 1 slice 2 (SPEC decision 40); milestone 2 slice 6's e2e run asserts no CSP violations with htmx loaded, before any screen depends on it |
| Safari quirks on phones | WebKit in e2e from milestone 1; the named pages checked at phone width |
| Migrations on real data from milestone 2 | The pre-migration backup, a migration fixture per tag, frozen migration files, the migration suite |
| Transfer legs double-counting before matching exists | Decision 34: no transfer leg can be created until milestone 5 |
| A bad import discovered after categorizing | Undo under decision 32 removes it, counts what is lost, and lets the corrected file in |
| Midnight and time zones | "Today" from `NAGE_TZ` with the bundled time-zone database; tests around date boundaries in milestone 2 |
| A real export leaks into the repo | Private hand-over, the anonymization checklist with the `999` prefix, the guard from milestone 1, review of every fixture change |
| Scope creep | SPEC section 4 is checked in every PR; a non-goal needs a spec amendment first |
| The second household member never adopts it | That member's first sign-in comes with milestone 6, when typing a cash expense and the categorize queue exist (SPEC decision 214); the release checklist needs both |
| Version 1 is more than four times its first size | The order of SPEC decision 210: the books first, in real use from milestone 3; `v1.0.0` after the plans; each milestone planned on its own and split there when it is larger than L, milestone 3 excepted (SPEC decision 262); nothing of a later milestone built early but what SPEC decision 243 settles |
| Milestone 3 is one branch of sixteen slices, about eighteen of milestone 2's size, and real use starts only at its end | The try on the laptop after slice 5a, with the household's real files; a slice cut again at its contract when it grows; migration 0003 open until the release; a later slice may be cut under 1.1, the usable outcome may not (SPEC decisions 262 and 268) |
| A released table that a later milestone needs changed | SPEC decision 243 settles in milestone 3's schema what the later milestones need; every CHECK of migration 0003 has a name, so a later migration changes one in two statements; rebuilding a table that others point at stays possible, dear and risky (SPEC decision 260) |
| Rules that change every year (sheltered accounts, income tax) | Dated tables from the official pages, their published examples as tests, every figure naming its year, a typed figure as a stand-in, a release before each January (SPEC decisions 235 and 236) |
| A plan trusted more than it deserves | Every figure about the future shows what it assumes and says that it is an estimate; three lines, not odds (SPEC decision 232) |
| One book's figures shown in another | Each book a file of its own, the sign-in in a file of the install (SPEC decision 237) |

## 8. What the plan needs from the maintainer, by milestone

- Before milestone 1: the GitHub repository `bngoller/nage` with `main` as default branch, squash and rebase merging turned off in its settings so a pull request merges with a merge commit (`gh repo edit bngoller/nage --enable-squash-merge=false --enable-rebase-merge=false`, decisions 64 and 66; from milestone 1 on no pull request is merged on GitHub and `main` is fast-forwarded instead, SPEC decision 79), Actions enabled with package write permission (decision 66: the token keeps GitHub's read-only default; the release workflow declares `packages: write` in milestone 2), the visibility decision (SPEC section 12, answered in decision 66: public), and, in the account's email settings, "Keep my email addresses private" and "Block command line pushes that expose my email" turned on.
- Milestone 1: review; answer SPEC section 12's merge-commit question before `main` moves, by a test on a throwaway private repository (decision 79: the merge commits GitHub made there carried the laptop's offset, whatever zone the request sent, so no pull request is merged on GitHub); once the final push has passed every check, turn on the repository setting that requires actions pinned to a full commit SHA (decision 82) and add the ruleset on `main` (decision 80: no deletion, no force-push, and the nine checks `fmt`, `clippy`, `check (all targets)`, `sqlx prepare check`, `deny licenses`, `test`, `docker`, `e2e` and `fixture-guard` required of every commit `main` is moved to, with no linear-history rule), so `main` moves only to a commit that passed every gate SPEC 10.4 names; then fast-forward `main` to the pull request's reviewed head with `git push origin <head>:main`, which marks the pull request merged, and check after `git fetch origin` that `origin/main` is that head (decision 79); then, once CI on `main` is green, push the annotated `v0.1.0` tag on that commit (decision 81).
- Milestone 2: the try of 0.2.0 on the laptop with the maintainer's phone; the checks before the tag of what the image holds and of the release's scripts (SPEC decision 207); at the close, the ruleset for `v*` tags (SPEC decision 168), the lock on releases (170), private security reports (185), Discussions (184), the tag push and the image made public (164), in place of the host-side deploy and the second user (SPEC decision 172).
- Milestone 3: nothing before slice 0. Before slice 2's first push, the private deny list and the Actions secret that holds it for the fixture guard (SPEC decision 267). After slice 4, a look at a real file on the formats page; after slice 5a, a try of the import pages on the laptop with the household's real files, which stay out of the tree and out of every session (SPEC decisions 267 and 268). By slice 9 at the latest, an anonymized export of each of the household's formats, copied into the tree by the maintainer's own command, with the account each covers and whether any is in USD, and the choice of where 0.3.0's book lives (SPEC decision 269). At the milestone's end, a hand count of one account's statement to check R2 and, if the book's place is the household server, its first deployment by its add-a-service checklist (section 5).
- Milestone 4: one look at the pages on a real Android phone.
- Milestones 5 and 6: a month of real use and the feedback note; at milestone 6, the second household member's first sign-in.
- Milestones 8 and 13: sample files for the formats and the currency those milestones add, from public samples, or anonymized as section 6 reads where a household bank gives one.
- Milestone 9: the latest statement for every account.
- Milestone 10: a hand sum of the statements for net worth.
- Milestone 25: the release checklist with the second member.
- Milestone 26: the decision on fetched prices, on the research brought to it.
- Milestones 28 to 30, and each December after: a look at the new year's rules before their release.
- Every milestone from 4 on: its own planning interview, where its slices are cut.
