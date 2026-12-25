// The home page, the shell around every page and the page behind the person's name, signed in with
// the state the set-up project saved (SPEC decisions 118, 119, 121, 277, 278 and 281): the balances
// of the starter accounts, the computer's rail, the page behind the name with the way to the
// change-password page and back, and the page for an unknown address. The phone's own bar is
// measured by tests/phone/home.spec.ts. Since slice 7 the account tests of the same chain
// (tests/accounts.spec.ts, tests/phone/accounts.spec.ts) add accounts under Assets on the server
// these tests share, in parallel with them, and since slice 7a the opening-balance tests fund some
// of them, so the home page is checked for the starter lines among whatever else it lists, never for
// a fixed list or a fixed total; no test funds a starter account, so each starter line stays at zero.
import type { Locator } from '@playwright/test';
import { trail } from '../lib/accounts';
import { BALANCES_LINE } from '../lib/day';
import { longName } from '../lib/opening-balance';
import { ACCENT, groundOf, SEE_THROUGH } from '../lib/palette';
import { expectInView, onPhone, openPerson, person, rooms } from '../lib/rooms';
import { HOUSEHOLD } from '../lib/session';
import { expect, test } from '../lib/test';

/** The box of `what`, or a box that fails every comparison of position when it is not shown. */
const NOWHERE = { x: Number.NaN, y: Number.NaN, width: Number.NaN, height: Number.NaN };

/** The names of a section's lines that are among `names`, in the order the page shows them. */
async function linesAmong(section: Locator, names: readonly string[]): Promise<string[]> {
    const shown = await section.locator('li .name').allTextContents();
    return shown.map((name) => name.trim()).filter((name) => names.includes(name));
}

/** The one line of the page for an unknown address (SPEC decision 279). */
const NOT_FOUND = 'Nage has no page at this address. The link may be old, or the address mistyped.';

/** A figure as Nage writes it at two decimals (SPEC 6.10). */
const FIGURE = /^-?\d{1,3}(,\d{3})*\.\d{2}$/;

/** The figure on the line of `name` among a section's lines. */
function figureOf(section: Locator, name: string): Locator {
    return section.locator('li').filter({ has: section.page().locator('.name', { hasText: new RegExp(`^${name}$`) }) }).locator('.amount');
}

/**
 * After a set-up with the starter accounts the home page names the day its balances are for and
 * lists Assets with Cash, Checking and Savings and Liabilities with Credit Card, in alphabetical
 * order among the accounts the chain's other tests may have added, each starter line at 0.00 since
 * no test funds one, with a total beside each heading and the Net worth line; no group heading
 * shows, since no test gives an account an owner. The totals are read for their form only: since
 * PLAN M2 slice 7a the opening-balance tests of the same chain fund accounts of their own on the
 * server these tests share. Which day it names is proven by the HTTP tests, with a clock they set
 * (decision 122).
 * Proves: decision 119 as a browser shows it (the day named, written as decision 280 has it; Assets
 * and Liabilities only; accounts at zero shown; alphabetical order; no group heading without an
 * owner; the Net worth line); W1's acceptance with the starter chart requested (the home page lists
 * it); decision 121 (both chains open the home page).
 */
test('the home page shows the starter accounts', async ({ page }) => {
    const response = await page.goto('/');
    expect(response?.status()).toBe(200);
    await expect(page).toHaveTitle('Nage');
    await expect(page.getByRole('heading', { level: 1, name: 'Home' })).toBeVisible();
    await expect(page.getByText(BALANCES_LINE)).toBeVisible();

    const sections = page.locator('section.balances');
    await expect(sections).toHaveCount(2);
    await expect(sections.nth(0).locator('h2 .name')).toHaveText('Assets');
    await expect(sections.nth(0).locator('h2 .amount')).toHaveText(FIGURE);
    const starterAssets = ['Cash', 'Checking', 'Savings'] as const;
    await expect.poll(() => linesAmong(sections.nth(0), starterAssets)).toEqual([...starterAssets]);
    for (const name of starterAssets) {
        await expect(figureOf(sections.nth(0), name), `the starter line ${name} at zero`).toHaveText('0.00');
    }
    await expect(sections.nth(1).locator('h2 .name')).toHaveText('Liabilities');
    await expect(sections.nth(1).locator('h2 .amount')).toHaveText(FIGURE);
    await expect.poll(() => linesAmong(sections.nth(1), ['Credit Card'])).toEqual(['Credit Card']);
    await expect(figureOf(sections.nth(1), 'Credit Card'), 'the starter line Credit Card at zero').toHaveText('0.00');
    await expect(page.locator('section.balances h3')).toHaveCount(0);
    await expect(page.locator('p.net-worth .name')).toHaveText('Net worth');
    await expect(page.locator('p.net-worth .amount')).toHaveText(FIGURE);
});

/**
 * At 1280 px the rail left of the content, named Rooms, shows Home and Accounts, one under the
 * other, and under them, at the rail's foot, the person's display name with the page's one Sign out
 * button under it; a phone's top and bar are in the page and not shown. Home is marked on the home
 * page; Accounts leads to the list and is marked there; the name leads to the page behind it and is
 * marked there; Home leads back; one mark at a time. In a window lower than the list the rail stays
 * in place while the page scrolls, and a name of 64 characters wraps inside the rail with Sign out
 * under it.
 * Proves: SPEC decisions 277 and 281 in Chromium: the rail named Rooms shows Home and Accounts, and
 * at its foot the person's display name with Sign out under it; Home is marked on the home page,
 * Accounts on the list, the name on the page behind it, one at a time; each leads to its page, and a
 * phone's top and bar are not shown.
 */
test('on a computer the rail holds the rooms and the person and marks the one in view', async ({ page }) => {
    expect(page.viewportSize(), "the computer's screen").toEqual({ width: 1280, height: 800 });
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: 'Home', exact: true })).toBeVisible();
    await expect(rooms(page), 'the rooms shown once').toHaveCount(1);
    await expect(rooms(page).getByRole('link')).toHaveText(['Home', 'Accounts']);
    await expect(person(page)).toHaveText(HOUSEHOLD.displayName);
    const signOut = page.getByRole('button', { name: 'Sign out', exact: true });
    await expect(signOut, 'Sign out shown once').toHaveCount(1);
    for (const [what, selector] of [
        ["a phone's top", 'header.bar.on-phone'],
        ["a phone's bar", 'nav.tabs'],
    ] as const) {
        await expect(page.locator(selector), `${what} in the page`).toHaveCount(1);
        await expect(page.locator(selector), `${what} not shown`).toBeHidden();
    }

    const list = (await rooms(page).boundingBox()) ?? NOWHERE;
    const content = (await page.getByRole('main').boundingBox()) ?? NOWHERE;
    expect(list.x + list.width, 'the rooms left of the content').toBeLessThanOrEqual(content.x);
    const home = (await rooms(page).getByRole('link', { name: 'Home', exact: true }).boundingBox()) ?? NOWHERE;
    const accounts = (await rooms(page).getByRole('link', { name: 'Accounts', exact: true }).boundingBox()) ?? NOWHERE;
    const name = (await person(page).boundingBox()) ?? NOWHERE;
    const leave = (await signOut.boundingBox()) ?? NOWHERE;
    expect(home.y + home.height, 'Accounts under Home').toBeLessThanOrEqual(accounts.y);
    expect(name.x + name.width, 'the name in the rail').toBeLessThanOrEqual(content.x);
    expect(name.y, "the name at the rail's foot, not under the rooms").toBeGreaterThan(600);
    expect(name.y + name.height, 'Sign out under the name').toBeLessThanOrEqual(leave.y);
    expect(leave.x, 'Sign out in line with the name').toBe(name.x);
    expect(leave.y + leave.height, 'Sign out on the screen').toBeLessThanOrEqual(800);

    await expectInView(page, 'Home');
    await rooms(page).getByRole('link', { name: 'Accounts', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Accounts', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe('/accounts');
    await expectInView(page, 'Accounts');

    // A window lower than the list: the page scrolls and the rail stays where it stands.
    await page.setViewportSize({ width: 1280, height: 480 });
    const kept = [
        ['the rooms', rooms(page)],
        ['the name', person(page)],
        ['Sign out', signOut],
    ] as const;
    const before: number[] = [];
    for (const [, part] of kept) {
        before.push(((await part.boundingBox()) ?? NOWHERE).y);
    }
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
    await expect.poll(() => page.evaluate(() => window.scrollY), 'the list, longer than the window, scrolled').toBeGreaterThan(100);
    for (const [index, [what, part]] of kept.entries()) {
        const after = ((await part.boundingBox()) ?? NOWHERE).y;
        expect(Math.abs(after - (before[index] ?? Number.NaN)), `${what} in place after a scroll`).toBeLessThanOrEqual(1);
    }
    await page.setViewportSize({ width: 1280, height: 800 });

    await openPerson(page);
    await expectInView(page, HOUSEHOLD.displayName);
    await rooms(page).getByRole('link', { name: 'Home', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Home', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe('/');
    await expectInView(page, 'Home');

    // The chain has one person, whose name is short: a name as long as one can be is written into
    // the page as it stands.
    const link = page.locator('a.who');
    await link.locator('span').evaluate((span, text) => {
        span.textContent = text;
    }, longName('Sam of the rail with it'));
    const rail = page.locator('header.bar.on-computer > .bar-inner');
    for (const [what, part] of [
        ['the line of a long name', link],
        ['the rail with a long name', rail],
    ] as const) {
        expect(await part.evaluate((element) => element.scrollWidth - element.clientWidth), `${what} holds all of it`).toBeLessThanOrEqual(0);
    }
    const railBox = (await rail.boundingBox()) ?? NOWHERE;
    const longBox = (await link.boundingBox()) ?? NOWHERE;
    const leaveBox = (await signOut.boundingBox()) ?? NOWHERE;
    expect(longBox.x + longBox.width, 'a long name inside the rail').toBeLessThanOrEqual(railBox.x + railBox.width);
    expect(longBox.y + longBox.height, 'Sign out under a long name').toBeLessThanOrEqual(leaveBox.y);
    expect(leaveBox.y + leaveBox.height, 'Sign out inside the rail under a long name').toBeLessThanOrEqual(railBox.y + railBox.height);
});

/**
 * The person's name in the rail, or the initial at a phone's top, leads to the page behind the
 * name: its heading is the display name, and its one panel, labelled You, holds the line Username
 * with the name the person signs in with at its right end, the Appearance group with its three
 * choices and the line Change password, in that order; on a computer the panel is as wide as one of
 * two side by side. One Sign out is shown on each device: on a phone the page's own,
 * outlined, under the panel; on a computer the rail's, and none on the page.
 * Proves: SPEC decisions 278 and 281 in Chromium and in WebKit: the name in the rail and the
 * initial each lead to /account, headed by the display name, with the panel You, the username, the
 * appearance and Change password; on a computer the page shows no Sign out button and the rail shows
 * the one there is; on a phone one Sign out stands under the panel, the only one shown.
 */
test('the page behind the name shows who is signed in, with a Sign out of its own on a phone alone', async ({ page }) => {
    await page.goto('/');
    await openPerson(page);
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(HOUSEHOLD.displayName);
    const main = page.getByRole('main');
    await expect(main.getByRole('region'), 'one panel').toHaveCount(1);
    const you = main.getByRole('region', { name: 'You', exact: true });
    await expect(you.getByRole('heading')).toHaveText('You');
    await expect(you.locator('dl.fact dt')).toHaveText(['Username']);
    await expect(you.locator('dl.fact dd')).toHaveText([HOUSEHOLD.username]);
    const appearance = you.getByRole('group', { name: 'Appearance', exact: true });
    await expect(appearance.getByRole('button')).toHaveText(['Automatic', 'Light', 'Dark']);
    await expect(you.getByRole('link')).toHaveText(['Change password']);
    const fact = (await you.locator('dl.fact').boundingBox()) ?? NOWHERE;
    const group = (await appearance.boundingBox()) ?? NOWHERE;
    const change = (await you.getByRole('link').boundingBox()) ?? NOWHERE;
    expect(fact.y + fact.height, 'the appearance under the username').toBeLessThanOrEqual(group.y + 1);
    expect(group.y + group.height, 'Change password under the appearance').toBeLessThanOrEqual(change.y + 1);
    const word = (await you.locator('dl.fact dt').boundingBox()) ?? NOWHERE;
    const username = (await you.locator('dl.fact dd').boundingBox()) ?? NOWHERE;
    const padding = await you.locator('dl.fact').evaluate((line) => Number.parseFloat(getComputedStyle(line).paddingRight));
    expect(word.x + word.width, 'Username left of the name').toBeLessThan(username.x);
    expect(
        Math.abs(fact.x + fact.width - padding - (username.x + username.width)),
        "the username at its line's right end",
    ).toBeLessThanOrEqual(1);

    const signOut = page.getByRole('button', { name: 'Sign out', exact: true });
    await expect(signOut, 'one Sign out shown').toHaveCount(1);
    if (onPhone(page)) {
        const own = main.getByRole('button', { name: 'Sign out', exact: true });
        await expect(own, "the page's own Sign out").toHaveCount(1);
        await expect.poll(() => groundOf(own), 'Sign out outlined, not yellow').toBe(SEE_THROUGH);
        const panel = (await you.boundingBox()) ?? NOWHERE;
        const leave = (await own.boundingBox()) ?? NOWHERE;
        expect(leave.y, 'Sign out under the panel').toBeGreaterThanOrEqual(panel.y + panel.height);
    } else {
        const panel = (await you.boundingBox()) ?? NOWHERE;
        const column = await main.evaluate((element) => {
            const style = getComputedStyle(element);
            return element.clientWidth - Number.parseFloat(style.paddingLeft) - Number.parseFloat(style.paddingRight);
        });
        expect(panel.width, 'the panel You about half as wide as the content').toBeGreaterThan(column * 0.4);
        expect(panel.width, 'the panel You no wider than one of two side by side').toBeLessThanOrEqual(column * 0.5);
        await expect(main.getByRole('button', { name: 'Sign out', exact: true }), 'no Sign out on the page').toHaveCount(0);
        await expect(page.locator('header.bar').getByRole('button', { name: 'Sign out', exact: true }), "the rail's Sign out").toBeVisible();
    }
});

/**
 * The line Change password on the page behind the name leads to the form, under the trail of the
 * display name, which leads back, and Change password; the shell marks the person there as well.
 * New password has the form's one hint. The yellow Save stands before the outlined Cancel, left of
 * it on a computer and above it on a phone, and Cancel leads back to the page behind the name. The
 * form is left without being sent: no e2e test changes the password (decision 121).
 * Proves: SPEC decisions 277 and 278 in Chromium and in WebKit: the line Change password leads to
 * its form, under the trail of the display name and Change password, with the name in the rail or
 * the initial marked; Save stands before the outlined Cancel, on a phone above it, and Cancel leads
 * back to the page behind the name; nothing is sent, so no password changes.
 */
test('Change password opens from the page behind the name and its Cancel leads back there', async ({ page }) => {
    const posts: string[] = [];
    page.on('request', (request) => {
        if (request.method() === 'POST') {
            posts.push(new URL(request.url()).pathname);
        }
    });
    await page.goto('/account');
    await page.getByRole('main').getByRole('link', { name: 'Change password', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Change password', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe('/account/password');
    await expect(trail(page).locator('li')).toHaveText([HOUSEHOLD.displayName, 'Change password']);
    await expect(trail(page).getByRole('link')).toHaveText([HOUSEHOLD.displayName]);
    await expect(trail(page).getByRole('link')).toHaveAttribute('href', '/account');
    await expectInView(page, HOUSEHOLD.displayName);
    for (const label of ['Current password', 'New password', 'New password again']) {
        await expect(page.getByLabel(label, { exact: true }), `the box ${label}`).toBeVisible();
    }
    const hint = 'At least 10 characters.';
    await expect(page.locator('.field small.help'), 'one hint on the form').toHaveText([hint]);
    const newPassword = page.locator('.field').filter({ has: page.getByLabel('New password', { exact: true }) });
    await expect(newPassword.locator('small.help'), 'the hint under New password').toHaveText([hint]);

    await expect(page.locator('main .actions > :is(a, button)')).toHaveText(['Save', 'Cancel']);
    const save = page.getByRole('button', { name: 'Save', exact: true });
    const cancel = page.getByRole('link', { name: 'Cancel', exact: true });
    await page.mouse.move(0, 0);
    await expect.poll(() => groundOf(save), 'Save painted yellow').toBe(ACCENT);
    await expect.poll(() => groundOf(cancel), 'Cancel outlined, not yellow').toBe(SEE_THROUGH);
    const saveBox = (await save.boundingBox()) ?? NOWHERE;
    const cancelBox = (await cancel.boundingBox()) ?? NOWHERE;
    if (onPhone(page)) {
        expect(saveBox.y + saveBox.height, 'Save above Cancel').toBeLessThanOrEqual(cancelBox.y);
    } else {
        expect(saveBox.x + saveBox.width, 'Save left of Cancel').toBeLessThanOrEqual(cancelBox.x);
        expect(Math.abs(saveBox.y - cancelBox.y), 'Save and Cancel on one row').toBeLessThanOrEqual(2);
    }

    await cancel.click();
    await expect(page.getByRole('heading', { level: 1, name: HOUSEHOLD.displayName, exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname, 'where Cancel leads').toBe('/account');
    expect(posts, 'nothing sent').toEqual([]);
});

/**
 * An address no page answers shows, with 404, the page for an unknown address inside the shell: a
 * heading, one line that never repeats the address, and one button, Home, which leads to the home
 * page; the shell names the person and marks nothing.
 * Proves: decisions 118, 277 and 279 as a browser shows them (the page for an unknown address,
 * behind the sign-in, with the shell and nothing marked; the address is never printed; Home).
 */
test('an unknown address shows the page for it, which leads to the home page', async ({ page }) => {
    const response = await page.goto('/no-such-page?words=put-here-by-a-link');
    expect(response?.status()).toBe(404);
    await expect(page).toHaveTitle('Nage');
    await expect(page.getByRole('heading', { level: 1, name: 'Page not found' })).toBeVisible();
    await expect(page.locator('main p')).toHaveText([NOT_FOUND]);
    await expect(page.locator('body')).not.toContainText('no-such-page');
    await expect(page.locator('body')).not.toContainText('put-here-by-a-link');
    await expect(person(page), 'the shell names the person').toBeVisible();
    await expectInView(page, null);
    await expect(page.getByRole('main').getByRole('button')).toHaveText(['Home']);
    await page.getByRole('main').getByRole('button', { name: 'Home', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Home', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe('/');
});
