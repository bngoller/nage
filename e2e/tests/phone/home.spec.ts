// The phone check on the home page, a named page of SPEC 10.3 (decisions 74, 119 and 121), and the
// phone's shell around it (decisions 277 and 281), in webkit-phone with the state the set-up project
// saved. Rule 2 measures real elements here: the mark and the name, one link to the home page, the
// person's initial, and the two tabs of the bar at the bottom. The page shows the starter accounts
// among the accounts the chain's other tests add; its check with a 64-character account name at the
// largest amount a form takes stands below, the account funded through the opening-balance form of
// PLAN M2 slice 7a (decision 149).
import { create, line, sectionPanel } from '../../lib/accounts';
import { LARGEST, enter, longName } from '../../lib/opening-balance';
import { INTERACTIVE_SELECTOR, MIN_TAP_TARGET_PX, expectPhoneLayout } from '../../lib/phone';
import { expectInView, openPerson, person, rooms } from '../../lib/rooms';
import { HOUSEHOLD } from '../../lib/session';
import { expect, test } from '../../lib/test';

/** The box of `what`, or a box that fails every comparison of position when it is not shown. */
const NOWHERE = { x: Number.NaN, y: Number.NaN, width: Number.NaN, height: Number.NaN };

/**
 * The home page, with the shell's top and its bar, passes both rules on a phone.
 * Proves: SPEC 10.3 "Phone layout (G6)" for the home page, which discharges decision 115's
 * assignment of the home page's own check; decision 74.
 */
test('the home page passes the phone check', async ({ page }) => {
    const response = await page.goto('/');
    expect(response?.status()).toBe(200);
    await expect(page.getByRole('heading', { level: 1, name: 'Home' })).toBeVisible();
    // The account tests of this chain add accounts on the server these tests share, so the page
    // holds the four starter lines at least.
    expect(await page.locator('section.balances li').count()).toBeGreaterThanOrEqual(4);
    await expect(rooms(page), 'the bar with the rooms').toBeVisible();
    await expectPhoneLayout(page);
});

/**
 * On a phone the bar named Rooms stands at the bottom of the window with Home and Accounts spread
 * across it, half each, a sign over each word, and stays there when a page longer than the window is
 * scrolled to its end; nothing of the page covers a tab on the way. The person's initial stands at the right of the top, right of the mark and the name, is read out
 * as the display name and leads to the page behind the name. Home is marked on the home page,
 * Accounts on the list and on the create form, which keeps the bar, and the initial on the page
 * behind the name, one mark at a time. The rail is in the page and not shown.
 * Proves: SPEC decisions 277 and 281 in WebKit: the bar named Rooms stands at the window's bottom,
 * also after a scroll, with Home and Accounts spread across it; the initial at the top right, read
 * out as the display name, leads to the page behind the name; Home, Accounts and the initial are
 * each marked on their own page alone, a form keeps the bar, and the rail is not shown.
 */
test('on a phone the bar holds the rooms and the top the person and the one in view is marked', async ({ page }) => {
    const { width, height } = page.viewportSize() ?? { width: Number.NaN, height: Number.NaN };
    /** Checks that the bar spans the window's width at its bottom. */
    const expectBarAtTheBottom = async (when: string): Promise<void> => {
        const bar = (await rooms(page).boundingBox()) ?? NOWHERE;
        expect(Math.abs(bar.y + bar.height - height), `the bar at the window's bottom ${when}`).toBeLessThanOrEqual(1);
        expect(bar.x, `the bar from the window's left edge ${when}`).toBe(0);
        expect(Math.abs(bar.width - width), `the bar as wide as the window ${when}`).toBeLessThanOrEqual(1);
    };

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: 'Home', exact: true })).toBeVisible();
    await expect(rooms(page).getByRole('link')).toHaveText(['Home', 'Accounts']);
    await expectBarAtTheBottom('on the home page');
    const home = (await rooms(page).getByRole('link', { name: 'Home', exact: true }).boundingBox()) ?? NOWHERE;
    const accounts = (await rooms(page).getByRole('link', { name: 'Accounts', exact: true }).boundingBox()) ?? NOWHERE;
    expect(home.x + home.width, 'Home left of Accounts').toBeLessThanOrEqual(accounts.x + 1);
    expect(Math.abs(home.y - accounts.y), 'the two tabs on one line').toBeLessThanOrEqual(1);
    expect(home.width, 'Home about half the bar').toBeGreaterThan(width * 0.45);
    expect(accounts.width, 'Accounts about half the bar').toBeGreaterThan(width * 0.45);
    const signs = await rooms(page)
        .locator('.sign')
        .evaluateAll((places) =>
            places.map((place) => {
                const sign = getComputedStyle(place, '::before');
                return { width: Number.parseFloat(sign.width), height: Number.parseFloat(sign.height) };
            }),
        );
    expect(signs, 'a sign on each tab').toHaveLength(2);
    for (const sign of signs) {
        expect(Math.min(sign.width, sign.height), "a tab's sign large enough to see").toBeGreaterThanOrEqual(16);
    }

    await expect(page.locator('header.bar.on-computer'), 'the rail in the page').toHaveCount(1);
    await expect(page.locator('header.bar.on-computer'), 'the rail not shown').toBeHidden();
    await expect(person(page), 'the initial of the person').toHaveText(HOUSEHOLD.displayName.slice(0, 1));
    const brand = (await page.locator('header.bar').getByRole('link', { name: 'Nage', exact: true }).boundingBox()) ?? NOWHERE;
    const initial = (await person(page).boundingBox()) ?? NOWHERE;
    expect(brand.x + brand.width, 'the initial right of the mark and the name').toBeLessThanOrEqual(initial.x);
    expect(brand.y < initial.y + initial.height && initial.y < brand.y + brand.height, 'the initial in one line with the mark').toBe(true);
    expect(width - (initial.x + initial.width), "the initial at the top's right").toBeLessThanOrEqual(24);
    expect(initial.y + initial.height, 'the initial at the top').toBeLessThanOrEqual(100);
    await expectInView(page, 'Home');

    await rooms(page).getByRole('link', { name: 'Accounts', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Accounts', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe('/accounts');
    await expectInView(page, 'Accounts');
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
    await expect.poll(() => page.evaluate(() => window.scrollY), 'the list, longer than the window, scrolled').toBeGreaterThan(0);
    await expectBarAtTheBottom('after a scroll');
    // At every place the list can be scrolled to, what a finger meets on the bar is the bar.
    const covered = await page.evaluate(() => {
        const bar = document.querySelector('nav.tabs');
        const end = document.documentElement.scrollHeight - window.innerHeight;
        const found: string[] = [];
        for (let top = 0; top <= end; top += 40) {
            window.scrollTo(0, top);
            for (const tab of bar?.querySelectorAll('a') ?? []) {
                const box = tab.getBoundingClientRect();
                const met = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
                if (met === null || !tab.contains(met)) {
                    found.push(`${tab.textContent ?? ''} at ${top}: ${met?.tagName ?? 'nothing'}`);
                }
            }
        }
        return found;
    });
    expect(covered, 'the tabs that something of the page covers').toEqual([]);

    await page.goto('/accounts/new?under=assets');
    await expect(page.getByRole('heading', { level: 1, name: 'New account under Assets', exact: true })).toBeVisible();
    await expectBarAtTheBottom('on a form');
    await expectInView(page, 'Accounts');

    await openPerson(page);
    await expectInView(page, HOUSEHOLD.displayName);
    await rooms(page).getByRole('link', { name: 'Home', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Home', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe('/');
    await expectInView(page, 'Home');
});

/**
 * The shell of the home page holds four controls on a phone and no more: the mark with the name, a
 * link to the home page, the initial, and the tabs Home and Accounts, each at least 44×44 CSS px.
 * Proves: SPEC decision 277 with 74: the mark with the name, the initial and the two tabs, four
 * controls and no more, are each at least 44 by 44 CSS px on the home page.
 */
test("every control of a phone's top and bar is at least 44 by 44", async ({ page }) => {
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: 'Home', exact: true })).toBeVisible();
    const targets = page.locator('header.bar, nav.tabs').locator(INTERACTIVE_SELECTOR).filter({ visible: true });
    await expect(targets).toHaveText(['Nage', HOUSEHOLD.displayName.slice(0, 1), 'Home', 'Accounts']);
    await expect(targets.nth(0), 'the mark and the name lead to the home page').toHaveAttribute('href', '/');
    for (const target of await targets.all()) {
        const box = (await target.boundingBox()) ?? NOWHERE;
        const what = (await target.textContent())?.trim() ?? '';
        expect(box.width, `width of "${what}" in the shell`).toBeGreaterThanOrEqual(MIN_TAP_TARGET_PX);
        expect(box.height, `height of "${what}" in the shell`).toBeGreaterThanOrEqual(MIN_TAP_TARGET_PX);
    }
});

/**
 * An account under Assets whose name has 64 characters, 40 of them one unbroken run, funded through
 * its opening-balance form at 999,999,999,999.99, the largest amount a form takes: the home page
 * lists it with that figure, the name wrapping inside its line and the figure inside the page, and
 * passes both rules; so does the accounts list, where its line keeps the name inside it.
 * Proves: Decisions 139, 142 and 149 with SPEC 10.3 and the pause's P8: an account with a
 * 64-character name holding an unbroken run of 40, funded at 999,999,999,999.99 through the form,
 * Home and the list pass both rules.
 */
test('the home page passes the phone check with a 64-character name at the largest amount', async ({ page }) => {
    const name = longName('Phone ob home large sum');
    const path = await create(page, 'assets', name);
    await enter(page, path, { date: '2026-09-30', amount: LARGEST });

    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: 'Home' })).toBeVisible();
    const row = page.locator('section.balances li').filter({ has: page.locator('.name', { hasText: name }) });
    await expect(row).toHaveCount(1);
    await expect(row.locator('.amount')).toHaveText(LARGEST);
    const width = page.viewportSize()?.width ?? 0;
    const nameBox = (await row.locator('.name').boundingBox()) ?? NOWHERE;
    const figureBox = (await row.locator('.amount').boundingBox()) ?? NOWHERE;
    expect(nameBox.x + nameBox.width, 'the name inside the page').toBeLessThanOrEqual(width);
    expect(figureBox.x + figureBox.width, 'the figure inside the page').toBeLessThanOrEqual(width);
    await expectPhoneLayout(page);

    await page.goto('/accounts');
    const listed = line(sectionPanel(page, 'Assets'), name);
    await expect(listed.locator('.amount')).toHaveText(LARGEST);
    const lineBox = (await listed.boundingBox()) ?? NOWHERE;
    const listedName = (await listed.locator('span.name').boundingBox()) ?? NOWHERE;
    expect(listedName.x + listedName.width, 'the name wrapped inside its line').toBeLessThanOrEqual(lineBox.x + lineBox.width);
    await expectPhoneLayout(page);
});
