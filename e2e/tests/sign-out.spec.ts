// Signing out where the device has it, in both chains (SPEC decisions 117, 119, 121, 277 and 278):
// in the rail on a computer, on the page behind the name on a phone. Each test signs in itself, in a
// browser without the saved state, so the session it ends is its own and the tests that share the
// server keep theirs.
import { signOut } from '../lib/rooms';
import { HOUSEHOLD, SIGNED_OUT, signIn } from '../lib/session';
import { expect, test } from '../lib/test';

test.use({ storageState: SIGNED_OUT });

/**
 * A person signs in and presses Sign out, on a computer in the rail of the home page, on a phone on
 * the page behind their name, reached through the initial: the sign-in page says Signed out. once,
 * as a status and not as an alert; a reload does not say it again; and the home address then leads
 * to the sign-in page, since the session is gone.
 * Proves: SPEC decisions 117, 277, 278 and 279 with INV-27 in Chromium and in WebKit: Sign out in
 * the rail, pressed on the home page, and Sign out on the page behind the name, reached through the
 * initial, each lead to the sign-in page, which says Signed out. once, as a status; the home address
 * then leads to the sign-in page.
 */
test('Sign out, where the device has it, leads to the sign-in page, which says so once', async ({ page }) => {
    await page.goto('/login');
    await signIn(page, HOUSEHOLD.username, HOUSEHOLD.password);
    await expect(page.getByRole('heading', { level: 1, name: 'Home', exact: true })).toBeVisible();

    await signOut(page);
    await expect(page.getByRole('heading', { level: 1, name: 'Sign in', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe('/login');
    await expect(page.locator('p.notice')).toHaveText(['Signed out.']);
    await expect(page.locator('p.notice')).toHaveAttribute('role', 'status');

    await page.reload();
    await expect(page.getByRole('heading', { level: 1, name: 'Sign in', exact: true })).toBeVisible();
    await expect(page.locator('p.notice')).toHaveCount(0);

    await page.goto('/');
    expect(new URL(page.url()).pathname, 'the home address after the sign-out').toBe('/login');
    await expect(page.locator('p.notice')).toHaveCount(0);
});

/**
 * After Sign out, the browser's Back button shows the sign-in page and not the page it showed
 * before: every page of Nage is sent with `Cache-Control: no-store`, so going back asks Nage again,
 * which sends a browser without a session to the sign-in page, and neither a balance nor the
 * person's name is on screen.
 * Measured: Playwright's WebKit asks Nage again on Back with or without the header, so in the
 * phone chain this test proves what the person sees and cannot notice a lost header; without the
 * header Chromium shows the earlier home page from its memory, so the chromium-desktop run and the
 * HTTP tests guard the header, as decision 121 says.
 * Proves: decision 119 (every answer but a served asset carries `Cache-Control: no-store`, so Back
 * after a sign-out leads to the sign-in page); INV-27 as seen from the device (no page behind the
 * sign-in is shown without a valid session); decision 121 (a test that signs out uses a fresh
 * browser context).
 */
test('Back after Sign out shows the sign-in page, not the home page', async ({ page }) => {
    await page.goto('/login');
    await signIn(page, HOUSEHOLD.username, HOUSEHOLD.password);
    await expect(page.getByRole('heading', { level: 1, name: 'Home', exact: true })).toBeVisible();

    await signOut(page);
    await expect(page.getByRole('heading', { level: 1, name: 'Sign in', exact: true })).toBeVisible();

    await page.goBack();
    await expect(page.getByRole('heading', { level: 1, name: 'Sign in', exact: true })).toBeVisible();
    expect(new URL(page.url()).pathname, 'the address after Back').toBe('/login');
    await expect(page.getByRole('heading', { level: 1, name: 'Home', exact: true })).toHaveCount(0);
    await expect(page.getByRole('heading', { level: 1, name: HOUSEHOLD.displayName, exact: true })).toHaveCount(0);
    await expect(page.getByText('Net worth')).toHaveCount(0);
});
