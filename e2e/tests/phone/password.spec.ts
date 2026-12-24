// The phone check on the change-password page and on the page behind the person's name (decisions
// 74, 115, 121 and 278), and the room every page leaves for the bar at the bottom (decision 277), in
// webkit-phone with the state the set-up project saved. The change-password form is never sent: no
// e2e test changes the password, which would end the other tests' sessions (decision 112), and a
// wrong current password would count towards the pause of decision 111 on the server the tests share.
import type { Locator, Page } from '@playwright/test';
import { archive, create, holdingArchives } from '../../lib/accounts';
import { enter, longName } from '../../lib/opening-balance';
import { INTERACTIVE_SELECTOR, MIN_TAP_TARGET_PX, expectNoHorizontalScroll, expectPhoneLayout } from '../../lib/phone';
import { rooms } from '../../lib/rooms';
import { HOUSEHOLD } from '../../lib/session';
import { expect, test } from '../../lib/test';

/** The box of `what`, or a box that fails every comparison of position when it is not shown. */
const NOWHERE = { x: Number.NaN, y: Number.NaN, width: Number.NaN, height: Number.NaN };

/**
 * The change-password page, with the bar of the rooms, does not scroll sideways on a phone.
 * Proves: SPEC 10.3 "Phone layout (G6)", rule 1, for the change-password page, which discharges
 * decision 115's assignment of its check to this slice; decision 277 (a form keeps the bar).
 */
test('the change-password page does not scroll sideways', async ({ page }) => {
    const response = await page.goto('/account/password');
    expect(response?.status()).toBe(200);
    await expect(page.getByRole('heading', { level: 1, name: 'Change password', exact: true })).toBeVisible();
    await expect(rooms(page), 'the bar with the rooms').toBeVisible();
    await expectNoHorizontalScroll(page);
});

/**
 * The page behind the name passes both rules, and rule 2 measures real elements on it: the three
 * buttons of the appearance, the line Change password and the page's own Sign out. A username of 64
 * characters wraps inside its line, and the page passes both rules with it too.
 * Proves: SPEC 10.3 with decision 278: the page behind the name does not scroll sideways, and its
 * three appearance buttons, its line Change password and its Sign out are each at least 44 by 44
 * CSS px.
 */
test('the page behind the name passes the phone check', async ({ page }) => {
    const response = await page.goto('/account');
    expect(response?.status()).toBe(200);
    await expect(page.getByRole('heading', { level: 1, name: HOUSEHOLD.displayName, exact: true })).toBeVisible();
    const targets = page.getByRole('main').locator(INTERACTIVE_SELECTOR).filter({ visible: true });
    await expect(targets).toHaveText(['Automatic', 'Light', 'Dark', 'Change password', 'Sign out']);
    for (const target of await targets.all()) {
        const box = (await target.boundingBox()) ?? NOWHERE;
        const what = (await target.textContent())?.trim() ?? '';
        expect(box.width, `width of "${what}"`).toBeGreaterThanOrEqual(MIN_TAP_TARGET_PX);
        expect(box.height, `height of "${what}"`).toBeGreaterThanOrEqual(MIN_TAP_TARGET_PX);
    }
    await expectPhoneLayout(page);

    // The chain has one person, whose username is short: one as long as a username can be is
    // written into the page as it stands. The panel cuts off what runs out of it, so the line is
    // measured and not the page alone.
    const line = page.locator('dl.fact');
    const username = line.locator('dd');
    await username.evaluate((element, text) => {
        element.textContent = text;
    }, longName('sam of the phone who is'));
    expect(await line.evaluate((element) => element.scrollWidth - element.clientWidth), 'a long username wraps inside its line').toBeLessThanOrEqual(0);
    const lineBox = (await line.boundingBox()) ?? NOWHERE;
    const nameBox = (await username.boundingBox()) ?? NOWHERE;
    expect(nameBox.x + nameBox.width, 'a long username inside its line').toBeLessThanOrEqual(lineBox.x + lineBox.width);
    await expectPhoneLayout(page);
});

/**
 * Scrolls the page in view to its end and checks that `control`, whole on the screen, and with it
 * every other control of the page's content, ends above the bar at the bottom.
 */
async function expectClearOfTheBar(page: Page, control: Locator, what: string): Promise<void> {
    await expect(control, what).toBeVisible();
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
    await expect
        .poll(() => page.evaluate(() => document.documentElement.scrollHeight - window.innerHeight - window.scrollY), {
            message: `the page of ${what} scrolled to its end`,
        })
        .toBeLessThanOrEqual(1);
    const bar = (await rooms(page).boundingBox()) ?? NOWHERE;
    const box = (await control.boundingBox()) ?? NOWHERE;
    expect(box.y, `${what} on the screen`).toBeGreaterThanOrEqual(0);
    expect(box.y + box.height, `${what} whole above the bar`).toBeLessThanOrEqual(bar.y);
    const lowest = await page
        .getByRole('main')
        .locator(INTERACTIVE_SELECTOR)
        .evaluateAll((controls) => Math.max(...controls.map((each) => each.getBoundingClientRect().bottom)));
    expect(lowest, `${what} the last control of its page`).toBeLessThanOrEqual(box.y + box.height + 1);
}

/**
 * Five pages, each scrolled to its end: Cancel on Change password and on the create form of an
 * account, Sign out on the page behind the name, Remove and Cancel, which share the last line of an
 * opening balance form that offers Remove, and on the accounts list Show archived, there because the
 * test archives an account of its own, stand whole above the bar, with no control of the page under
 * them. Show archived has nothing of its own under it, so it is the one that shows a room too small.
 * Proves: SPEC decision 277: scrolled to its end, a page's last control stands whole above the bar:
 * Cancel on Change password and on the create form of an account, Sign out on the page behind the
 * name, the last control of an opening balance form that offers Remove, and Show archived or the
 * last line of the accounts list.
 */
test('the last button of a page stands clear of the bar at the bottom', async ({ page, baseURL }) => {
    const cancel = page.getByRole('link', { name: 'Cancel', exact: true });
    await page.goto('/account/password');
    await expectClearOfTheBar(page, cancel, 'Cancel on Change password');

    await page.goto('/accounts/new?under=assets');
    await expectClearOfTheBar(page, cancel, 'Cancel on the create form of an account');

    await page.goto('/account');
    await expectClearOfTheBar(page, page.getByRole('main').getByRole('button', { name: 'Sign out', exact: true }), 'Sign out on the page behind the name');

    const path = await create(page, 'assets', 'Phone clear of the bar');
    await enter(page, path, { date: '2026-09-30', amount: '10.00' });
    await page.goto(`${path}/opening-balance`);
    await expectClearOfTheBar(page, page.getByRole('link', { name: 'Remove', exact: true }), 'Remove on the opening balance form');
    await expectClearOfTheBar(page, cancel, 'Cancel on the opening balance form');

    const archived = 'Phone archived for the bar';
    const unused = await create(page, 'assets', archived);
    await holdingArchives(baseURL, () => archive(page, unused, archived));
    await page.goto('/accounts');
    await expectClearOfTheBar(page, page.getByRole('link', { name: /^Show archived \(\d+\)$/ }), 'Show archived on the accounts list');
});
