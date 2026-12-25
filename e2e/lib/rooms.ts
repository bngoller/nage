// The shell of a page that knows who is signed in (SPEC decisions 277 and 281), as the screen's
// width shows it: on a computer a rail with the rooms, the person's name and Sign out; on a phone
// the person's initial at the top and the rooms in a bar at the bottom. The page carries both and
// shows one of the two. A locator by role finds only what is shown, so the helpers name the same
// thing on both devices.
import { expect, type Locator, type Page } from '@playwright/test';
import { HOUSEHOLD } from './session';

/**
 * Whether the page in view has a phone's width, below the style file's one switch point of 48rem.
 * The number stands in the comparison itself, where the look's own test (nage-web's tests/look.rs)
 * reads it and holds it equal to the style file's.
 */
export function onPhone(page: Page): boolean {
    return (page.viewportSize()?.width ?? 0) < 768;
}

/** The rooms as the screen shows them: the rail's list on a computer, the bar on a phone. */
export function rooms(page: Page): Locator {
    return page.getByRole('navigation', { name: 'Rooms', exact: true });
}

/**
 * The way to the page behind the person's name as the screen shows it: the name in the rail on a
 * computer, the initial at the top on a phone, which a screen reader reads out as the name.
 */
export function person(page: Page): Locator {
    return page.locator('header.bar').getByRole('link', { name: HOUSEHOLD.displayName, exact: true });
}

/** Opens the page behind the person's name through the shell and waits for it. */
export async function openPerson(page: Page): Promise<void> {
    await person(page).click();
    await expect(page.getByRole('heading', { level: 1, name: HOUSEHOLD.displayName, exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname, 'the address of the page behind the name').toBe('/account');
}

/**
 * Checks that the shell marks `name` as in view and nothing else: `Home`, `Accounts`, the person's
 * display name, or `null` when it marks nothing.
 */
export async function expectInView(page: Page, name: string | null): Promise<void> {
    await expect(rooms(page), 'the rooms shown once, in the rail or on the bar').toHaveCount(1);
    const marked = page.locator('header.bar, nav.tabs').locator('[aria-current]').filter({ visible: true });
    await expect(marked, `what the shell marks as in view: ${name ?? 'nothing'}`).toHaveCount(name === null ? 0 : 1);
    if (name !== null) {
        await expect(marked, 'what the shell marks as in view').toHaveAccessibleName(name);
        await expect(marked).toHaveAttribute('aria-current', 'page');
    }
}

/**
 * Presses Sign out where the device has it: in the rail of the page in view on a computer, on the
 * page behind the name, opened through the initial, on a phone.
 */
export async function signOut(page: Page): Promise<void> {
    if (onPhone(page)) {
        await openPerson(page);
        await page.getByRole('main').getByRole('button', { name: 'Sign out', exact: true }).click();
    } else {
        await page.locator('header.bar').getByRole('button', { name: 'Sign out', exact: true }).click();
    }
}
