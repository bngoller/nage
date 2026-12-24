// The appearance switch in a browser (SPEC decisions 123, 124 and 278), in both chains with the
// state the set-up project saved: each choice made on the page behind the person's name, the palette
// the pages then wear and the choice marked, and Automatic following the device's setting. Every
// test has its browser context of its own, so the appearance cookie a test sets is seen by no other
// test; the device's setting is emulated with `page.emulateMedia`.
import type { Page } from '@playwright/test';
import { ACCENT, PALETTES, type Palette, groundOf, painted } from '../lib/palette';
import { HOUSEHOLD } from '../lib/session';
import { expect, test } from '../lib/test';

/** The three choices of the Appearance group, in the order the page shows them. */
const CHOICES = ['Automatic', 'Light', 'Dark'] as const;

type Choice = (typeof CHOICES)[number];

/**
 * Waits until the page in view paints `palette`, failing with `message`; it asks again while a
 * form's answer is still on its way.
 */
async function expectPainted(page: Page, palette: Palette, message: string): Promise<void> {
    await expect.poll(() => painted(page), { message }).toEqual(PALETTES[palette]);
}

/**
 * The Appearance group of the page behind the name, which is in view: its three choices in order,
 * side by side in one row of equal parts, each joined to the one before it.
 */
async function appearance(page: Page) {
    const group = page.getByRole('main').getByRole('group', { name: 'Appearance', exact: true });
    const buttons = group.getByRole('button');
    await expect(buttons, 'the three choices of the Appearance group').toHaveText([...CHOICES]);
    const boxes: { x: number; y: number; width: number; height: number }[] = [];
    for (const choice of CHOICES) {
        boxes.push((await group.getByRole('button', { name: choice, exact: true }).boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 });
    }
    for (const [index, box] of boxes.entries()) {
        const first = boxes[0] ?? box;
        expect(Math.abs(box.y - first.y), `${CHOICES[index]} in one row with Automatic`).toBeLessThanOrEqual(1);
        expect(Math.abs(box.width - first.width), `${CHOICES[index]} as wide as Automatic, one joined switch of equal parts`).toBeLessThanOrEqual(1.5);
        const previous = boxes[index - 1];
        if (previous !== undefined) {
            expect(box.x, `${CHOICES[index]} right of ${CHOICES[index - 1]}`).toBeGreaterThan(previous.x);
            // The two share the 2 px edge between them.
            expect(
                Math.abs(box.x - (previous.x + previous.width)),
                `${CHOICES[index]} joined to ${CHOICES[index - 1]}, with no gap`,
            ).toBeLessThanOrEqual(2.5);
        }
    }
    return group;
}

/** The group marks `chosen` as the appearance in force, filled with the accent, and the other two as not. */
async function expectMarked(page: Page, chosen: Choice): Promise<void> {
    const group = await appearance(page);
    for (const choice of CHOICES) {
        const button = group.getByRole('button', { name: choice, exact: true });
        await expect(button, `${choice} marked as ${choice === chosen ? '' : 'not '}in force`).toHaveAttribute(
            'aria-pressed',
            choice === chosen ? 'true' : 'false',
        );
        const fill = await groundOf(button);
        if (choice === chosen) {
            expect(fill, `${choice}, the choice in force, filled with the accent`).toBe(ACCENT);
        } else {
            expect(fill, `${choice}, not in force, not filled with the accent`).not.toBe(ACCENT);
        }
    }
}

/** Presses `choice` in the Appearance group of the page behind the name, which is in view. */
async function choose(page: Page, choice: Choice): Promise<void> {
    await (await appearance(page)).getByRole('button', { name: choice, exact: true }).click();
}

/** Checks that the page in view is the page behind the name. */
async function expectBehindTheName(page: Page): Promise<void> {
    expect(new URL(page.url()).pathname, 'the page after the choice').toBe('/account');
    await expect(page.getByRole('heading', { level: 1, name: HOUSEHOLD.displayName, exact: true })).toBeVisible();
}

/** Opens the home page, checks that it paints `palette`, and returns to the page behind the name. */
async function expectHomePainted(page: Page, palette: Palette, message: string): Promise<void> {
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1, name: 'Home', exact: true })).toBeVisible();
    await expectPainted(page, palette, message);
    await page.goto('/account');
}

/**
 * On a device set to dark the page behind the name is dark with no choice made; Light chosen there,
 * among three choices that stand in one row of equal parts, brings the person back to the same page,
 * which then carries `data-theme="light"`, paints the light palette although the device is dark, and
 * marks Light as the choice in force, filled with the accent while the other two are not; the home
 * page is light too. On a device set to light, Dark chosen there does the same with the dark palette;
 * Automatic chosen then removes the mark, so both pages follow the light device again, and is marked.
 * Proves: SPEC decisions 123, 124 and 278 in Chromium and in WebKit: Light on a dark device, Dark on
 * a light one and Automatic, chosen on /account, each lead back to it, paint its palette there and on
 * the home page, and stand marked and filled with the accent, the other two not, the three buttons in
 * one row of equal parts.
 */
test('each appearance chosen on the page behind the name paints the pages and keeps the person there', async ({ page }) => {
    const html = page.locator('html');

    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/account');
    await expectPainted(page, 'dark', 'the page behind the name on a dark device before any choice');

    await choose(page, 'Light');
    await expectPainted(page, 'light', 'the page wears the palette chosen: Light on a dark device');
    await expect(html).toHaveAttribute('data-theme', 'light');
    await expectBehindTheName(page);
    await expectMarked(page, 'Light');
    await expectHomePainted(page, 'light', 'the home page wears the palette chosen: Light on a dark device');

    await page.emulateMedia({ colorScheme: 'light' });
    await choose(page, 'Dark');
    await expectPainted(page, 'dark', 'the page wears the palette chosen: Dark on a light device');
    await expect(html).toHaveAttribute('data-theme', 'dark');
    await expectBehindTheName(page);
    await expectMarked(page, 'Dark');
    await expectHomePainted(page, 'dark', 'the home page wears the palette chosen: Dark on a light device');

    await choose(page, 'Automatic');
    await expect(html, 'no palette mark once Automatic is chosen').not.toHaveAttribute('data-theme');
    await expectPainted(page, 'light', 'the page follows the light device once Automatic is chosen');
    await expectBehindTheName(page);
    await expectMarked(page, 'Automatic');
    await expectHomePainted(page, 'light', 'the home page follows the light device once Automatic is chosen');
});

/**
 * With no choice made, the page behind the name carries no palette mark, marks Automatic as in force
 * and paints the dark palette on a device set to dark and the light one when the device turns light;
 * a page without rooms, the closed set-up page, follows the device the same way.
 * Proves: decision 124 and decision 123: without a choice the page is dark or light as the
 * emulated device prefers
 */
test("Automatic follows the device's setting", async ({ page }) => {
    const html = page.locator('html');

    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/account');
    await expectPainted(page, 'dark', "the page follows the device's setting: dark");
    await page.emulateMedia({ colorScheme: 'light' });
    await expectPainted(page, 'light', "the page follows the device's setting: light");
    await expect(html, 'no palette mark without a choice').not.toHaveAttribute('data-theme');
    await expectMarked(page, 'Automatic');

    await page.goto('/setup');
    await expect(html, 'no palette mark without a choice').not.toHaveAttribute('data-theme');
    await expectPainted(page, 'light', "the closed set-up page follows the device's setting: light");
    await page.emulateMedia({ colorScheme: 'dark' });
    await expectPainted(page, 'dark', "the closed set-up page follows the device's setting: dark");
});
