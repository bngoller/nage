// The opening balance's pages as the e2e suite drives them (PLAN M2 slice 7a, decisions 140 to
// 146, in the words of SPEC decisions 274 and 276): the form an account's page leads to, its two
// boxes and its tick box, the fact on the account's page, and the day the form names as today.
// Every test enters opening balances on accounts of its own (lib/accounts.ts), so that no figure
// another test can change is read.
import { expect, type Locator, type Page } from '@playwright/test';
import { send } from './accounts';
import { pageDay } from './day';

/** The form's one hint, under Day (SPEC decision 276). */
export const DAY_HINT = 'The day before your first file starts. For a file from 1 Oct: 30 Sep.';

/** The line at the top of a refused form, `boxes` the count of boxes that need a change (decision 274). */
export function refused(boxes: 'One box needs a change.' | 'Two boxes need a change.'): string {
    return `Not saved. ${boxes}`;
}

/** The line under an empty Day box (decision 274). */
export const EMPTY_DATE = 'Pick the day.';

/** The line under an amount Nage cannot read, such as one whose comma is out of place, in a book of two decimals (decision 274). */
export const COMMA_OUT_OF_PLACE = 'Nage cannot read that as an amount. Type it as 1,234.56.';

/**
 * The line under a day after today (decision 274), which names today as a page writes a day
 * (decision 280); `today`, written as 2026-09-30, is the day the form takes as today.
 */
export function afterToday(today: string): string {
    return `That is after today, ${pageDay(today)}. Pick today or an earlier day.`;
}

/** The line of the Remove page that a typed zero leads to (decision 276). */
export const TYPED_ZERO = 'You typed 0. An account that starts at zero needs none.';

/** What the Remove page says a removal does (decision 276). */
export const REMOVING =
    'This takes the amount out of every balance. It cannot be brought back; note the amount and the day if you may need them.';

/** The tick box's words under Assets and under Liabilities (decision 276). */
export const TICK = {
    assets: 'It was overdrawn',
    liabilities: 'It was in credit',
} as const;

/** The largest amount a form takes at two decimals (decision 142). */
export const LARGEST = '999,999,999,999.99';

/** An unbroken run of 40 letters (decision 139). */
export const RUN = 'Abcdefghij'.repeat(4);

/** A name of 64 characters, the run of 40 then `words`, which must be 23 characters long. */
export function longName(words: string): string {
    const name = `${RUN} ${words}`;
    expect(name, `the name ending in "${words}" has 64 characters`).toHaveLength(64);
    return name;
}

/** The Day box of the form in view, or of `scope`. */
export function dateBox(scope: Page | Locator): Locator {
    return scope.getByLabel('Day', { exact: true });
}

/** The amount box of the form in view, or of `scope`: Balance under Assets, Amount owed under Liabilities. */
export function amountBox(scope: Page | Locator): Locator {
    return scope.getByLabel(/^(Balance|Amount owed)$/);
}

/** The tick box of the form in view, or of `scope`. */
export function tickBox(scope: Page | Locator): Locator {
    return scope.getByRole('checkbox');
}

/** The account page's facts, the names and the values, in the order the page shows them. */
export function facts(page: Page): { names: Locator; values: Locator } {
    return { names: page.locator('dl.facts dt'), values: page.locator('dl.facts dd') };
}

/** The account page's actions, in the order of its HTML. */
export function actions(page: Page): Locator {
    return page.locator('.doing .actions > a');
}

/** The account page's yellow action, the one link of its actions drawn as a button without an outline. */
export function yellowAction(page: Page): Locator {
    return page.locator('.doing .actions > a.button:not(.outline)');
}

/**
 * The day the form in view takes as today, read from the Day box's latest day: since SPEC decision
 * 276 no help line names it.
 */
export async function today(page: Page): Promise<string> {
    await expect(dateBox(page)).toHaveAttribute('max', /^\d{4}-\d{2}-\d{2}$/);
    return (await dateBox(page).getAttribute('max')) ?? '';
}

/** The day after `day`, both written as 2026-09-30. */
export function dayAfter(day: string): string {
    const next = new Date(`${day}T00:00:00Z`);
    next.setUTCDate(next.getUTCDate() + 1);
    return next.toISOString().slice(0, 10);
}

/** What a form is sent with: the two boxes and the tick. */
export interface Figure {
    date: string;
    amount: string;
    belowZero?: boolean;
}

/** Fills the boxes of the form in view, or of `scope`, with `figure`. */
export async function fill(scope: Page | Locator, figure: Figure): Promise<void> {
    await dateBox(scope).fill(figure.date);
    await amountBox(scope).fill(figure.amount);
    await tickBox(scope).setChecked(figure.belowZero ?? false);
}

/**
 * Enters `figure` as the opening balance of the account at `path` through its form and checks
 * that the account's page says so.
 */
export async function enter(page: Page, path: string, figure: Figure): Promise<void> {
    await page.goto(`${path}/opening-balance`);
    await fill(page, figure);
    const status = await send(page, page.getByRole('button', { name: 'Save', exact: true }));
    expect(status, 'the save answers with the way to the account page').toBe(303);
    // The notice is waited for first: in WebKit the address can still be the form's for a moment
    // after the answer to the POST, until the account's page has replaced it.
    await expect(page.locator('main p.notice')).toHaveText('Opening balance saved.');
    expect(new URL(page.url()).pathname).toBe(path);
}
