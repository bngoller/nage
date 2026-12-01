// The account pages in both chains (PLAN M2 slice 7, decisions 128 to 137 and 139, in the words
// of SPEC decisions 273 to 276), with the state the set-up project saved: the menu's Accounts
// entry, the list, creating an account and a category, changing one, the clash of two saves,
// archiving and unarchiving with the pages that ask first, the Not yet of an account that holds
// something and of a sub-category inside an archived one, a category's archive page, and a built-in
// account's page; a test whose title begins
// "on a computer" runs in the desktop chain alone and proves the computer's order (a section's New
// line beside its heading, a confirmation's main button first, the clash page's Save mine first).
// Every test uses names of its own, so that no test depends on another's data on the shared
// server, and none expects a fixed count beside Show archived: only that the link appears and that
// the count rises by one. No account here is given an owner, so the home page's lines keep no group
// heading (tests/home.spec.ts), and every place a page writes here stands without a person.
import {
    accountPath,
    archive,
    archivedCount,
    create,
    holdingArchives,
    line,
    notice,
    sectionPanel,
    send,
    trail,
} from '../lib/accounts';
import { openMenu } from '../lib/menu';
import { enter } from '../lib/opening-balance';
import { ACCENT, groundOf, SEE_THROUGH } from '../lib/palette';
import { expectPhoneLayout } from '../lib/phone';
import { expect, test } from '../lib/test';

/** The box of `what`, or a box that fails every comparison of position when it is not shown. */
const NOWHERE = { x: Number.NaN, y: Number.NaN, width: Number.NaN, height: Number.NaN };

/** An account page's four actions while it is neither archived nor built in (SPEC decision 276). */
const ACCOUNT_ACTIONS = ['Opening balance', 'Change account', 'Add sub-account', 'Archive'];

/** The archive page's sentence for an account (SPEC decision 275). */
const ARCHIVE_ACCOUNT = 'It leaves the lists and takes no new entries. Nothing is deleted; you can bring it back.';

/** The archive page's sentences for a category (SPEC decision 275). */
const ARCHIVE_CATEGORY =
    'It leaves the lists and takes no new entries. Its entries stay in every report. Nothing is deleted; you can bring it back.';

/**
 * The menu lists Home, Accounts and Change password, and its Accounts entry leads to the list,
 * which the menu then marks as the page in view. The list's one yellow button reads New account or
 * category; the balances line names the day; the three groups are Accounts (Assets, Liabilities),
 * Categories (Income, Expenses) and Built in (Equity); + New account stands with Assets and
 * Liabilities, + New category with Income and Expenses, nothing with Equity; the starter accounts
 * under Assets show 0.00 and the section its total; categories and Equity show no figure; and the
 * built-in accounts Uncategorized, Opening Balances and Valuation Changes are marked built in, each
 * line a link to its account's page.
 * Proves: Decisions 129, 131 and 137 in Chromium and in WebKit: the menu's Accounts entry and the
 * list's groups.
 */
test('the menu leads to Accounts, whose list shows the sections and the built-in accounts', async ({ page }) => {
    await page.goto('/');
    const menu = await openMenu(page);
    await expect(menu.getByRole('link')).toHaveText(['Home', 'Accounts', 'Change password']);
    await menu.getByRole('link', { name: 'Accounts', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Accounts', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe('/accounts');
    const marked = await openMenu(page);
    await expect(marked.getByRole('link', { name: 'Accounts', exact: true })).toHaveAttribute('aria-current', 'page');
    await expect(marked.getByRole('link', { name: 'Home', exact: true })).not.toHaveAttribute('aria-current');

    const main = page.locator('main');
    await expect(main.locator('a.button')).toHaveText(['New account or category']);
    await expect(main.locator('a.button')).toHaveAttribute('href', '/accounts/new');
    await expect(main.getByText(/^Balances at the end of \d{4}-\d{2}-\d{2}\.$/)).toBeVisible();
    await expect(main.locator('section.group > h2')).toHaveText(['Accounts', 'Categories', 'Built in']);
    await expect(main.locator('section.kind h3')).toHaveText(['Assets', 'Liabilities', 'Income', 'Expenses', 'Equity']);
    for (const [name, add] of [
        ['Assets', '+ New account'],
        ['Liabilities', '+ New account'],
        ['Income', '+ New category'],
        ['Expenses', '+ New category'],
    ] as const) {
        await expect(sectionPanel(page, name).locator('a.add'), `the New line of ${name}`).toHaveText([add]);
    }
    await expect(sectionPanel(page, 'Equity').locator('a.add'), 'no New line under Equity').toHaveCount(0);

    const assets = sectionPanel(page, 'Assets');
    await expect(assets.locator('.panel-head .amount'), "the section's total, whatever the chain's other tests funded").toHaveText(
        /^-?\d{1,3}(,\d{3})*\.\d{2}$/,
    );
    for (const name of ['Cash', 'Checking', 'Savings']) {
        await expect(line(assets, name).locator('.amount'), `the balance of ${name}`).toHaveText('0.00');
        await expect(line(assets, name)).toHaveAttribute('href', /^\/accounts\/[1-9][0-9]*$/);
    }
    await expect(line(sectionPanel(page, 'Liabilities'), 'Credit Card').locator('.amount')).toHaveText('0.00');
    const expenses = sectionPanel(page, 'Expenses');
    await expect(expenses.locator('.amount'), 'no figure under Expenses').toHaveCount(0);
    await expect(sectionPanel(page, 'Income').locator('.amount'), 'no figure under Income').toHaveCount(0);
    await expect(line(expenses, 'Uncategorized').locator('.tag')).toHaveText(['built in']);
    await expect(line(expenses, 'Groceries').locator('.tag')).toHaveCount(0);
    const equity = sectionPanel(page, 'Equity');
    await expect(equity.locator('ul.rows span.name')).toHaveText(['Opening Balances', 'Valuation Changes']);
    await expect(equity.locator('ul.rows .tag')).toHaveText(['built in', 'built in']);
    await expect(equity.locator('.amount'), 'no figure under Equity').toHaveCount(0);
});

/**
 * New account or category opens What do you want to add?, whose Something you have leads to the
 * form New account under Assets, under the trail Accounts, New account, its Inside on the line
 * Assets, which stands for directly under it, and its Cancel leading to the list; the account
 * created there opens its own page, which says Rainy day created. once: the page loaded again says
 * nothing; its place reads Assets › Rainy day and its facts are Owner Joint, Balance 0.00 and
 * Opening balance None yet (decision 141). Its Add sub-account opens the same form with the trail
 * Accounts, the account, New account, its Inside on the account's line, and Cancel, which leads
 * back to its page; a name with a colon sent from it comes back with the same trail, way back and
 * place; the account created there sits inside it, its page under the trail Accounts, the one that
 * holds it, itself, its place Assets › Rainy day › Umbrella, says Umbrella created. once, and the
 * page of the one that holds it lists it under Sub-accounts. A message left waiting by a create
 * whose page was not opened is not shown on the page of the one that holds it, which clears it
 * unseen.
 * Proves: Decisions 132 and 137 with P10 and SPEC decisions 273 and 276 in Chromium and in WebKit:
 * create through the choice page and through Add sub-account, its trail and Cancel, the place
 * written with the angle, the message once.
 */
test('an account is created inside another and its page says so once', async ({ page }) => {
    await page.goto('/accounts');
    await page.getByRole('link', { name: 'New account or category', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'New account or category' })).toBeVisible();
    await expect(page.getByRole('heading', { level: 2, name: 'What do you want to add?' })).toBeVisible();
    await expect(page.locator('ul.choose strong')).toHaveText([
        'Something you have',
        'Something you owe',
        'A kind of income',
        'A kind of spending',
    ]);
    await page.getByRole('link', { name: /^Something you have/ }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'New account under Assets' })).toBeVisible();
    await expect(trail(page).locator('li')).toHaveText(['Accounts', 'New account']);
    await expect(page.getByLabel('Inside', { exact: true }).locator('option:checked')).toHaveText('Assets');
    await expect(page.getByLabel('Inside', { exact: true }).locator('option').first(), "the list's first line, the section's own").toHaveText('Assets');
    await expect(page.getByLabel('Owner', { exact: true }).locator('option:checked')).toHaveText('Joint');
    await expect(page.getByRole('link', { name: 'Cancel', exact: true })).toHaveAttribute('href', '/accounts');
    await page.getByLabel('Name', { exact: true }).fill('Rainy day');
    expect(await send(page, page.getByRole('button', { name: 'Create', exact: true }))).toBe(303);
    await expect(page.getByRole('heading', { level: 1, name: 'Rainy day', exact: true })).toBeVisible();
    const parent = accountPath(page);
    await expect(page.locator('p.place')).toHaveText('Assets › Rainy day');
    await expect(notice(page)).toHaveText('Rainy day created.');
    await expect(notice(page)).toHaveAttribute('role', 'status');
    await page.reload();
    await expect(page.getByRole('heading', { level: 1, name: 'Rainy day', exact: true })).toBeVisible();
    await expect(notice(page), 'the message shown once').toHaveCount(0);
    await expect(page.locator('dl.facts dt')).toHaveText(['Owner', 'Balance', 'Opening balance']);
    await expect(page.locator('dl.facts dd')).toHaveText(['Joint', '0.00', 'None yet']);

    await page.getByRole('link', { name: 'Add sub-account', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'New account under Assets' })).toBeVisible();
    await expect(trail(page).locator('li')).toHaveText(['Accounts', 'Rainy day', 'New account']);
    await expect(trail(page).getByRole('link')).toHaveText(['Accounts', 'Rainy day']);
    await expect(page.getByLabel('Inside', { exact: true }).locator('option:checked')).toHaveText('Rainy day');
    await page.getByRole('link', { name: 'Cancel', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Rainy day', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(parent);
    await expect(notice(page)).toHaveCount(0);

    await page.getByRole('link', { name: 'Add sub-account', exact: true }).click();
    await page.getByLabel('Name', { exact: true }).fill('Rain: coat');
    expect(await send(page, page.getByRole('button', { name: 'Create', exact: true }))).toBe(422);
    await expect(trail(page).locator('li'), 'the refused form keeps its trail').toHaveText(['Accounts', 'Rainy day', 'New account']);
    await expect(page.getByRole('link', { name: 'Cancel', exact: true })).toHaveAttribute('href', parent);
    await expect(page.getByLabel('Inside', { exact: true }).locator('option:checked')).toHaveText('Rainy day');
    await page.getByLabel('Name', { exact: true }).fill('Umbrella');
    expect(await send(page, page.getByRole('button', { name: 'Create', exact: true }))).toBe(303);
    await expect(page.getByRole('heading', { level: 1, name: 'Umbrella', exact: true })).toBeVisible();
    await expect(page.locator('p.place')).toHaveText('Assets › Rainy day › Umbrella');
    await expect(trail(page).locator('li')).toHaveText(['Accounts', 'Rainy day', 'Umbrella']);
    await expect(notice(page)).toHaveText('Umbrella created.');
    await page.reload();
    await expect(page.getByRole('heading', { level: 1, name: 'Umbrella', exact: true })).toBeVisible();
    await expect(notice(page), 'the message shown once').toHaveCount(0);

    await trail(page).getByRole('link', { name: 'Rainy day', exact: true }).click();
    expect(new URL(page.url()).pathname).toBe(parent);
    await expect(notice(page), "the message shown on no other account's page").toHaveCount(0);
    const inside = page.getByRole('region', { name: 'Sub-accounts', exact: true });
    await expect(inside.locator('span.name')).toHaveText(['Umbrella']);
    await expect(line(inside, 'Umbrella').locator('.amount')).toHaveText('0.00');

    const rainy = parent.slice('/accounts/'.length);
    const waiting = await page.request.post(new URL(`/accounts/new?under=assets&inside=${rainy}`, page.url()).toString(), {
        form: { name: 'Galoshes', inside: rainy },
        headers: { origin: new URL(page.url()).origin },
        maxRedirects: 0,
    });
    expect(waiting.status(), 'the create answers with the way to its page, which is not opened').toBe(303);
    await page.goto(parent);
    await expect(page.getByRole('heading', { level: 1, name: 'Rainy day', exact: true })).toBeVisible();
    await expect(notice(page), "the waiting message shown on another account's page").toHaveCount(0);
    await line(page.getByRole('region', { name: 'Sub-accounts', exact: true }), 'Galoshes').click();
    await expect(page.getByRole('heading', { level: 1, name: 'Galoshes', exact: true })).toBeVisible();
    await expect(notice(page), "the message cleared unseen by another account's page").toHaveCount(0);
});

/**
 * + New category under Expenses opens New category under Expenses, with no Owner; a name with a
 * colon is refused with 422: the line at the top says Not created. and that one box needs a
 * change, the line under the name says A name cannot hold a colon (:). Use a dash., and the name
 * typed is kept. The corrected name creates the category, whose page says Pet supplies created.,
 * offers Change category, Add sub-category and Archive and no sentence about never deleting;
 * Change category opens its form under the trail Accounts, the category, Change, with its one hint
 * under Inside; a new name with a colon is refused with 422, the line at the top saying Not saved.
 * and the name box alone marked; a new name and a place inside another category are saved, and
 * the category's page, under its new place, says Pet care changed. once.
 * Proves: Decisions 132, 134 and 136 with SPEC decisions 274 and 276 in Chromium and in WebKit: the
 * refused form keeps what was typed and says it in two parts, the change saves and says so.
 */
test('a category is created, refused for a colon, changed, and its page says so once', async ({ page }) => {
    await page.goto('/accounts');
    await sectionPanel(page, 'Expenses').getByRole('link', { name: '+ New category', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'New category under Expenses' })).toBeVisible();
    await expect(trail(page).locator('li')).toHaveText(['Accounts', 'New category']);
    await expect(page.getByLabel('Owner', { exact: true }), 'no owner under Expenses').toHaveCount(0);
    const name = page.getByLabel('Name', { exact: true });
    await name.fill('Pets: supplies');
    expect(await send(page, page.getByRole('button', { name: 'Create', exact: true }))).toBe(422);
    await expect(page.getByRole('heading', { level: 1, name: 'New category under Expenses' })).toBeVisible();
    await expect(notice(page)).toHaveText('Not created. One box needs a change.');
    await expect(notice(page)).toHaveAttribute('role', 'alert');
    await expect(page.locator('.field small.problem')).toHaveText(['A name cannot hold a colon (:). Use a dash.']);
    await expect(name).toHaveValue('Pets: supplies');
    await expect(name).toHaveAttribute('aria-invalid', 'true');

    await name.fill('Pet supplies');
    expect(await send(page, page.getByRole('button', { name: 'Create', exact: true }))).toBe(303);
    await expect(page.getByRole('heading', { level: 1, name: 'Pet supplies', exact: true })).toBeVisible();
    const path = accountPath(page);
    await expect(page.locator('p.place')).toHaveText('Expenses › Pet supplies');
    await expect(notice(page)).toHaveText('Pet supplies created.');
    await expect(page.locator('.doing .actions > a')).toHaveText(['Change category', 'Add sub-category', 'Archive']);
    await expect(page.locator('.doing p.note'), 'no sentence about never deleting').toHaveCount(0);

    await page.getByRole('link', { name: 'Change category', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Change category' })).toBeVisible();
    await expect(trail(page).locator('li')).toHaveText(['Accounts', 'Pet supplies', 'Change']);
    await expect(page.locator('.field small.help')).toHaveText([
        'It stays under Expenses. To have it under Income, make a new one there and archive this one.',
    ]);
    await expect(page.getByLabel('Name', { exact: true })).toHaveValue('Pet supplies');
    await expect(page.getByLabel('Inside', { exact: true }).locator('option:checked')).toHaveText('Expenses');
    await expect(page.getByLabel('Owner', { exact: true })).toHaveCount(0);
    await expect(page.getByRole('link', { name: 'Cancel', exact: true })).toHaveAttribute('href', path);
    await page.getByLabel('Name', { exact: true }).fill('Pet: care');
    expect(await send(page, page.getByRole('button', { name: 'Save', exact: true }))).toBe(422);
    await expect(notice(page)).toHaveText('Not saved. One box needs a change.');
    await expect(notice(page)).toHaveAttribute('role', 'alert');
    await expect(page.getByLabel('Name', { exact: true })).toHaveValue('Pet: care');
    await expect(page.getByLabel('Name', { exact: true })).toHaveAttribute('aria-invalid', 'true');
    await expect(page.getByLabel('Inside', { exact: true })).not.toHaveAttribute('aria-invalid', 'true');
    await page.getByLabel('Name', { exact: true }).fill('Pet care');
    await page.getByLabel('Inside', { exact: true }).selectOption({ label: 'Health' });
    expect(await send(page, page.getByRole('button', { name: 'Save', exact: true }))).toBe(303);
    await expect(page.getByRole('heading', { level: 1, name: 'Pet care', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(path);
    await expect(page.locator('p.place')).toHaveText('Expenses › Health › Pet care');
    await expect(trail(page).locator('li')).toHaveText(['Accounts', 'Health', 'Pet care']);
    await expect(notice(page)).toHaveText('Pet care changed.');
    await expect(notice(page)).toHaveAttribute('role', 'status');
    await page.reload();
    await expect(page.getByRole('heading', { level: 1, name: 'Pet care', exact: true })).toBeVisible();
    await expect(notice(page), 'the message shown once').toHaveCount(0);
});

/**
 * Two pages show the change form of one category. The first renames it and moves it inside
 * another; the second, which still shows the old values, renames it too and is refused with 409:
 * the line at the top says Not saved. Its name was changed while you were working., the page names
 * the category by its saved place, Saved now shows the name saved and nothing of the place, which
 * the second page did not change, and Your change holds the name typed and the place saved now,
 * written as a line of the pick list; Cancel leads to the category. Save mine then saves the second
 * name, and the place the first save chose stays.
 * Proves: Decision 134 with P2 and SPEC decisions 274 to 276 in Chromium and in WebKit: two pages of
 * one form, the later save refused with what is saved, Save mine then saved, the other save's
 * untouched box kept.
 */
test('two saves of one account clash and the later one is shown what is saved', async ({ page }) => {
    const path = await create(page, 'income', 'Side job');
    await page.goto(`${path}/edit`);
    await expect(page.getByRole('heading', { level: 1, name: 'Change category' })).toBeVisible();

    const other = await page.context().newPage();
    await other.goto(`${path}/edit`);
    await other.getByLabel('Name', { exact: true }).fill('Side work');
    await other.getByLabel('Inside', { exact: true }).selectOption({ label: 'Salary' });
    expect(await send(other, other.getByRole('button', { name: 'Save', exact: true }))).toBe(303);
    await expect(notice(other)).toHaveText('Side work changed.');
    await expect(other.locator('p.place')).toHaveText('Income › Salary › Side work');
    await other.close();

    await page.getByLabel('Name', { exact: true }).fill('Gig income');
    expect(await send(page, page.getByRole('button', { name: 'Save', exact: true }))).toBe(409);
    await expect(notice(page)).toHaveText('Not saved. Its name was changed while you were working.');
    await expect(notice(page)).toHaveAttribute('role', 'alert');
    await expect(page.locator('p.place')).toHaveText('Income › Salary › Side work');
    const saved = page.getByRole('region', { name: 'Saved now', exact: true });
    await expect(saved.locator('dt')).toHaveText(['Name']);
    await expect(saved.locator('dd')).toHaveText(['Side work']);
    const yours = page.getByRole('region', { name: 'Your change', exact: true });
    await expect(yours.getByLabel('Name', { exact: true })).toHaveValue('Gig income');
    await expect(yours.getByLabel('Inside', { exact: true }).locator('option:checked')).toHaveText('Salary');
    await expect(yours.locator('.field small.help'), 'no hint under Inside on this page').toHaveCount(0);
    await expect(page.getByRole('link', { name: 'Cancel', exact: true })).toHaveAttribute('href', path);

    expect(await send(page, page.getByRole('button', { name: 'Save mine', exact: true }))).toBe(303);
    await expect(page.getByRole('heading', { level: 1, name: 'Gig income', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(path);
    await expect(page.locator('p.place'), "the other save's place kept").toHaveText('Income › Salary › Gig income');
    await expect(notice(page)).toHaveText('Gig income changed.');
});

/**
 * An account at zero: Archive opens the page that asks, under the trail Accounts, the account,
 * Archive, with its sentence, whose Cancel leads back with nothing done; its Archive archives it,
 * and its page says Old jar archived., marks it archived, says what that means and offers Unarchive
 * and Change name, which opens a form that holds the name alone; its opening-balance form leads
 * back to its page (decision 140). The list then hides it, and Show archived, with its count risen
 * by one, shows it in its place, marked archived, with Hide archived. Unarchive asks the same way,
 * with its sentence and Cancel, and its Unarchive brings it back to the list, the page saying Old
 * jar unarchived. and offering its four actions again, the count back to where it was.
 * Proves: Decisions 131 and 135 with P4 and P12 and SPEC decisions 275 and 276 in Chromium and in
 * WebKit: the pages that ask, the archived mark and Change name, Show archived appearing with its
 * count risen by one.
 */
test('an account at zero is archived and unarchived after confirming', async ({ page, baseURL }) => {
    const path = await create(page, 'assets', 'Old jar');
    await holdingArchives(baseURL, async () => {
        const before = await archivedCount(page);
        await expect(line(sectionPanel(page, 'Assets'), 'Old jar')).toBeVisible();

        await page.goto(path);
        await expect(page.locator('.doing p.note'), 'no sentence about never deleting').toHaveCount(0);
        await page.getByRole('link', { name: 'Archive', exact: true }).click();
        await expect(page.getByRole('heading', { level: 1, name: 'Archive Old jar?' })).toBeVisible();
        expect(new URL(page.url()).pathname).toBe(`${path}/archive`);
        await expect(trail(page).locator('li')).toHaveText(['Accounts', 'Old jar', 'Archive']);
        await expect(page.locator('p.place')).toHaveText('Assets › Old jar');
        await expect(page.getByText(ARCHIVE_ACCOUNT, { exact: true })).toBeVisible();
        await page.getByRole('link', { name: 'Cancel', exact: true }).click();
        await expect(page.getByRole('heading', { level: 1, name: 'Old jar', exact: true })).toBeVisible();
        expect(new URL(page.url()).pathname).toBe(path);
        await expect(page.locator('p.place .tag')).toHaveCount(0);

        await page.getByRole('link', { name: 'Archive', exact: true }).click();
        expect(await send(page, page.getByRole('button', { name: 'Archive', exact: true }))).toBe(303);
        await expect(page.getByRole('heading', { level: 1, name: 'Old jar', exact: true })).toBeVisible();
        expect(new URL(page.url()).pathname).toBe(path);
        await expect(notice(page)).toHaveText('Old jar archived.');
        await expect(page.locator('p.place .tag')).toHaveText(['archived']);
        await expect(page.getByText('This account is archived: it is hidden from the lists and takes no new entries.')).toBeVisible();
        await expect(page.locator('.doing .actions > a')).toHaveText(['Unarchive', 'Change name']);
        await expect(page.locator('.doing p.note')).toHaveCount(0);
        await page.getByRole('link', { name: 'Change name', exact: true }).click();
        await expect(page.getByRole('heading', { level: 1, name: 'Change name' })).toBeVisible();
        await expect(page.getByLabel('Name', { exact: true })).toHaveValue('Old jar');
        await expect(page.getByLabel('Inside', { exact: true })).toHaveCount(0);
        await expect(page.getByLabel('Owner', { exact: true })).toHaveCount(0);
        // An archived account's opening-balance form leads to its page (decision 140).
        await page.goto(`${path}/opening-balance`);
        await expect(page.getByRole('heading', { level: 1, name: 'Old jar', exact: true })).toBeVisible();
        expect(new URL(page.url()).pathname, "the archived account's opening-balance form leads to its page").toBe(path);

        expect(await archivedCount(page), 'the count beside Show archived risen by one').toBe(before + 1);
        await expect(line(sectionPanel(page, 'Assets'), 'Old jar'), 'an archived account hidden').toHaveCount(0);
        await page.getByRole('link', { name: `Show archived (${before + 1})`, exact: true }).click();
        expect(new URL(page.url()).search).toBe('?archived=shown');
        const shown = line(sectionPanel(page, 'Assets'), 'Old jar');
        await expect(shown.locator('.tag')).toHaveText(['archived']);
        await expect(shown.locator('.amount')).toHaveText('0.00');
        await expect(page.getByRole('link', { name: 'Hide archived', exact: true })).toHaveAttribute('href', '/accounts');

        await shown.click();
        await page.getByRole('link', { name: 'Unarchive', exact: true }).click();
        await expect(page.getByRole('heading', { level: 1, name: 'Unarchive Old jar?' })).toBeVisible();
        await expect(trail(page).locator('li')).toHaveText(['Accounts', 'Old jar', 'Unarchive']);
        await expect(page.getByText('It returns to the lists and takes new entries again.', { exact: true })).toBeVisible();
        await expect(page.getByRole('link', { name: 'Cancel', exact: true })).toHaveAttribute('href', path);
        expect(await send(page, page.getByRole('button', { name: 'Unarchive', exact: true }))).toBe(303);
        await expect(notice(page)).toHaveText('Old jar unarchived.');
        await expect(page.locator('p.place .tag')).toHaveCount(0);
        await expect(page.locator('.doing .actions > a')).toHaveText(ACCOUNT_ACTIONS);

        expect(await archivedCount(page), 'the count back where it was').toBe(before);
        await expect(line(sectionPanel(page, 'Assets'), 'Old jar')).toBeVisible();
    });
});

/**
 * An account under Assets that holds its opening balance of 120.00: its Archive opens the page
 * that asks, which says in place of its sentence Not yet. It holds 120.00, and only an account at
 * zero can be archived. and offers the one outlined button Back, painted without the yellow,
 * leading to the account, with no Archive and no Cancel; on a phone that page passes the phone
 * check. Once the opening balance is removed, the same page says its sentence and offers Archive and
 * Cancel; when another page enters an opening balance before Archive is sent, the save answers 422
 * with the same page saying Not yet. and nothing is archived. Removed again, its Archive archives the
 * account, whose page says so and marks it archived.
 * Proves: Milestone 3 slice 0 item 6 with INV-12 in Chromium and in WebKit: the archive page of an
 * account with an opening balance says Not yet. with what it holds and offers Back alone, and in
 * WebKit that page passes the phone check (SPEC 10.3: no sideways scrolling, every line, link and
 * button at least 44 by 44 CSS px); once the balance is removed the page offers Archive and Cancel
 * and the account is archived.
 */
test('an account that holds its opening balance is told Not yet and is archived once that balance is removed', async ({ page, baseURL }, testInfo) => {
    const path = await create(page, 'assets', 'Coin tin');
    await enter(page, path, { date: '2026-09-30', amount: '120.00' });

    await page.getByRole('link', { name: 'Archive', exact: true }).click();
    expect(new URL(page.url()).pathname).toBe(`${path}/archive`);
    await expect(page.getByRole('heading', { level: 1, name: 'Archive Coin tin?' })).toBeVisible();
    await expect(trail(page).locator('li')).toHaveText(['Accounts', 'Coin tin', 'Archive']);
    await expect(page.locator('p.place')).toHaveText('Assets › Coin tin');
    await expect(page.locator('p.not-yet')).toHaveText('Not yet. It holds 120.00, and only an account at zero can be archived.');
    await expect(page.getByText(ARCHIVE_ACCOUNT, { exact: true }), 'no sentence of what will happen').toHaveCount(0);
    const back = page.getByRole('link', { name: 'Back', exact: true });
    await expect(back).toHaveAttribute('href', path);
    await expect(back).toHaveClass(/\boutline\b/);
    await page.mouse.move(0, 0);
    await expect.poll(() => groundOf(back), 'Back outlined, its panel showing through, not yellow').toBe(SEE_THROUGH);
    await expect(page.locator('main .actions > :is(a, button)'), 'Back the one button').toHaveText(['Back']);
    await expect(page.getByRole('button', { name: 'Archive', exact: true })).toHaveCount(0);
    await expect(page.getByRole('link', { name: 'Cancel', exact: true })).toHaveCount(0);
    if (testInfo.project.name === 'webkit-phone') {
        await expectPhoneLayout(page);
    }
    await back.click();
    await expect(page.getByRole('heading', { level: 1, name: 'Coin tin', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(path);
    await expect(page.locator('p.place .tag'), 'nothing archived').toHaveCount(0);

    await page.goto(`${path}/opening-balance/remove`);
    expect(await send(page, page.getByRole('button', { name: 'Remove', exact: true }))).toBe(303);
    await expect(notice(page)).toHaveText('Opening balance removed.');

    await page.goto(`${path}/archive`);
    await expect(page.getByRole('heading', { level: 1, name: 'Archive Coin tin?' })).toBeVisible();
    await expect(page.locator('p.not-yet')).toHaveCount(0);
    await expect(page.getByText(ARCHIVE_ACCOUNT, { exact: true })).toBeVisible();
    await expect(page.getByRole('link', { name: 'Cancel', exact: true })).toHaveAttribute('href', path);
    await expect(page.getByRole('link', { name: 'Back', exact: true })).toHaveCount(0);

    // Another page enters an opening balance while this one offers Archive: the save decides again.
    const other = await page.context().newPage();
    await enter(other, path, { date: '2026-09-30', amount: '120.00' });
    await other.close();
    expect(await send(page, page.getByRole('button', { name: 'Archive', exact: true })), 'the archive refused at the save').toBe(422);
    expect(new URL(page.url()).pathname).toBe(`${path}/archive`);
    await expect(page.getByRole('heading', { level: 1, name: 'Archive Coin tin?' })).toBeVisible();
    await expect(page.locator('p.not-yet')).toHaveText('Not yet. It holds 120.00, and only an account at zero can be archived.');
    await expect(page.locator('main .actions > :is(a, button)'), 'Back the one button').toHaveText(['Back']);
    await page.goto(path);
    await expect(page.locator('p.place .tag'), 'nothing archived').toHaveCount(0);
    await page.goto(`${path}/opening-balance/remove`);
    expect(await send(page, page.getByRole('button', { name: 'Remove', exact: true }))).toBe(303);

    await page.goto(`${path}/archive`);
    await expect(page.getByText(ARCHIVE_ACCOUNT, { exact: true })).toBeVisible();
    await holdingArchives(baseURL, async () => {
        expect(await send(page, page.getByRole('button', { name: 'Archive', exact: true }))).toBe(303);
    });
    await expect(page.getByRole('heading', { level: 1, name: 'Coin tin', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(path);
    await expect(notice(page)).toHaveText('Coin tin archived.');
    await expect(page.locator('p.place .tag')).toHaveText(['archived']);
});

/**
 * A category under Expenses: its Archive opens the page that asks, under the trail Accounts, the
 * category, Archive, with its place, the sentence It leaves the lists and takes no new entries. Its
 * entries stay in every report. Nothing is deleted; you can bring it back., and Archive and Cancel;
 * its Archive archives it, and its page says so and marks it archived. The unarchive page looks
 * first as well: a sub-category archived, then the category that holds it, its Unarchive opens a page
 * that says Not yet. Card games, which holds it, is archived. Unarchive that one first. with Back
 * alone and no Unarchive button.
 * Proves: Milestone 3 slice 0 item 6 with D5 in Chromium and in WebKit: a category's archive page
 * says It leaves the lists and takes no new entries. Its entries stay in every report. Nothing is
 * deleted; you can bring it back. with Archive and Cancel, and its Archive archives it.
 */
test("a category's archive page says its entries stay in every report", async ({ page, baseURL }) => {
    const path = await create(page, 'expenses', 'Board games');
    await page.getByRole('link', { name: 'Archive', exact: true }).click();
    expect(new URL(page.url()).pathname).toBe(`${path}/archive`);
    await expect(page.getByRole('heading', { level: 1, name: 'Archive Board games?' })).toBeVisible();
    await expect(trail(page).locator('li')).toHaveText(['Accounts', 'Board games', 'Archive']);
    await expect(page.locator('p.place')).toHaveText('Expenses › Board games');
    await expect(page.getByText(ARCHIVE_CATEGORY, { exact: true })).toBeVisible();
    await expect(page.getByText(ARCHIVE_ACCOUNT, { exact: true }), "the account's sentence alone is not shown").toHaveCount(0);
    await expect(page.locator('p.not-yet')).toHaveCount(0);
    await expect(page.locator('main .actions > :is(a, button)')).toHaveText(['Archive', 'Cancel']);
    await expect(page.getByRole('link', { name: 'Cancel', exact: true })).toHaveAttribute('href', path);
    await holdingArchives(baseURL, async () => {
        expect(await send(page, page.getByRole('button', { name: 'Archive', exact: true }))).toBe(303);
    });
    await expect(page.getByRole('heading', { level: 1, name: 'Board games', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(path);
    await expect(notice(page)).toHaveText('Board games archived.');
    await expect(page.locator('p.place .tag')).toHaveText(['archived']);

    // The unarchive page looks first too: a sub-category inside an archived category is told Not yet.
    const holder = await create(page, 'expenses', 'Card games');
    const chips = await create(page, 'expenses', 'Poker chips', 'Card games');
    await holdingArchives(baseURL, async () => {
        await archive(page, chips, 'Poker chips');
        await archive(page, holder, 'Card games');
    });
    await page.goto(chips);
    await page.getByRole('link', { name: 'Unarchive', exact: true }).click();
    expect(new URL(page.url()).pathname).toBe(`${chips}/unarchive`);
    await expect(page.getByRole('heading', { level: 1, name: 'Unarchive Poker chips?' })).toBeVisible();
    await expect(page.locator('p.not-yet')).toHaveText('Not yet. Card games, which holds it, is archived. Unarchive that one first.');
    await expect(page.locator('main .actions > :is(a, button)'), 'Back the one button').toHaveText(['Back']);
    await expect(page.getByRole('link', { name: 'Back', exact: true })).toHaveAttribute('href', chips);
    await expect(page.getByRole('button', { name: 'Unarchive', exact: true })).toHaveCount(0);
});

/**
 * Opening Balances, a line of Equity on the list, opens a page that marks it built in, says what
 * Nage uses it for and that it always stays and may be renamed, and offers one action, Change name,
 * which opens a form that holds the name alone, with Cancel leading back; nothing there archives
 * it, and its archive address is the page for an unknown address.
 * Proves: Decision 133 with INV-11 and SPEC decisions 273 and 276 in Chromium and in WebKit: the
 * built-in mark, its sentence, Change name and no Archive.
 */
test('a built-in account says what Nage uses it for and offers only a change of name', async ({ page }) => {
    await page.goto('/accounts');
    await line(sectionPanel(page, 'Equity'), 'Opening Balances').click();
    await expect(page.getByRole('heading', { level: 1, name: 'Opening Balances', exact: true })).toBeVisible();
    const path = accountPath(page);
    await expect(page.locator('p.place > span')).toHaveText('Equity › Opening Balances');
    await expect(page.locator('p.place .tag')).toHaveText(['built in']);
    await expect(page.locator('p.about')).toHaveText([
        'Nage uses this account itself: every opening balance is entered against it. It always stays here and cannot be archived. You may rename it.',
    ]);
    await expect(page.locator('.doing .actions > a')).toHaveText(['Change name']);
    await expect(page.getByRole('link', { name: 'Archive', exact: true })).toHaveCount(0);
    await expect(page.locator('.doing p.note')).toHaveCount(0);
    await expect(page.locator('dl.facts')).toHaveCount(0);

    await page.getByRole('link', { name: 'Change name', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Change name' })).toBeVisible();
    await expect(trail(page).locator('li')).toHaveText(['Accounts', 'Opening Balances', 'Change']);
    await expect(page.getByLabel('Name', { exact: true })).toHaveValue('Opening Balances');
    await expect(page.getByLabel('Inside', { exact: true })).toHaveCount(0);
    await expect(page.getByRole('link', { name: 'Cancel', exact: true })).toHaveAttribute('href', path);

    const response = await page.goto(`${path}/archive`);
    expect(response?.status()).toBe(404);
    await expect(page.getByRole('heading', { level: 1, name: 'Page not found' })).toBeVisible();
});

/**
 * At 1280 px each section's + New line stands on the heading's row, right of the heading and above
 * the section's lines, and a confirmation's Archive, the yellow main button, stands first: left of
 * Cancel, on the same row.
 * Proves: Decision 130 with P10 and P12 in Chromium: the computer's seen order of the list's New
 * lines and of a confirmation's buttons.
 */
test("on a computer a section's New line stands beside its heading and a confirmation's main button comes first", async ({ page }) => {
    expect(page.viewportSize(), "the computer's screen").toEqual({ width: 1280, height: 800 });
    const path = await create(page, 'expenses', 'Desk order');
    await page.goto('/accounts');
    for (const name of ['Assets', 'Liabilities', 'Income', 'Expenses']) {
        const panel = sectionPanel(page, name);
        const heading = (await panel.locator('h3').boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 };
        const add = (await panel.locator('a.add').boundingBox()) ?? { x: 0, y: 900, width: 0, height: 0 };
        const first = (await panel.locator('ul.rows > li').first().boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 };
        expect(add.x, `the New line of ${name} right of its heading`).toBeGreaterThanOrEqual(heading.x + heading.width);
        expect(
            add.y < heading.y + heading.height && heading.y < add.y + add.height,
            `the New line of ${name} on its heading's row`,
        ).toBe(true);
        expect(add.y + add.height, `the New line of ${name} above its lines`).toBeLessThanOrEqual(first.y + 1);
    }

    await page.goto(`${path}/archive`);
    await expect(page.getByRole('heading', { level: 1, name: 'Archive Desk order?' })).toBeVisible();
    const main = (await page.getByRole('button', { name: 'Archive', exact: true }).boundingBox()) ?? { x: 900, y: 0, width: 0, height: 0 };
    const keep = (await page.getByRole('link', { name: 'Cancel', exact: true }).boundingBox()) ?? { x: 0, y: 900, width: 0, height: 0 };
    expect(main.x + main.width, 'Archive left of Cancel').toBeLessThanOrEqual(keep.x);
    expect(Math.abs(main.y - keep.y), 'Archive and Cancel on one row').toBeLessThanOrEqual(2);
});

/**
 * At 1280 px the account's page after two people changed the same thing shows the yellow Save mine,
 * painted in the accent, first, left of Cancel on the same row, as the HTML orders them.
 * Proves: SPEC decision 275 with the pause's P1 in Chromium: at 1280 px the account's page after
 * two people changed the same thing shows the yellow Save mine first, left of Cancel on the same
 * row.
 */
test('on a computer the clash page of an account puts Save mine first', async ({ page }) => {
    expect(page.viewportSize(), "the computer's screen").toEqual({ width: 1280, height: 800 });
    const path = await create(page, 'assets', 'Desk clash');
    await page.goto(`${path}/edit`);
    const other = await page.context().newPage();
    await other.goto(`${path}/edit`);
    await other.getByLabel('Name', { exact: true }).fill('Desk clash first');
    expect(await send(other, other.getByRole('button', { name: 'Save', exact: true }))).toBe(303);
    await other.close();

    await page.getByLabel('Name', { exact: true }).fill('Desk clash second');
    expect(await send(page, page.getByRole('button', { name: 'Save', exact: true }))).toBe(409);
    await expect(notice(page)).toHaveText('Not saved. Its name was changed while you were working.');
    const mine = page.getByRole('button', { name: 'Save mine', exact: true });
    await expect(mine).not.toHaveClass(/\boutline\b/);
    await page.mouse.move(0, 0);
    await expect.poll(() => groundOf(mine), 'Save mine painted yellow').toBe(ACCENT);
    const mineBox = (await mine.boundingBox()) ?? NOWHERE;
    const cancel = (await page.getByRole('link', { name: 'Cancel', exact: true }).boundingBox()) ?? NOWHERE;
    expect(mineBox.x + mineBox.width, 'Save mine left of Cancel').toBeLessThanOrEqual(cancel.x);
    expect(Math.abs(mineBox.y - cancel.y), 'Save mine and Cancel on one row').toBeLessThanOrEqual(2);
});
