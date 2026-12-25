// A day as a page writes it (SPEC decision 280): the day's number and the month's first three
// letters, with the year after it only when it is not this year's. A date box, the value it sends
// and an address keep the form 2026-09-30, which is how the tests hold a day; `pageDay` gives what
// the page then shows. The suite's servers run in UTC (serve.mjs hands them --tz UTC), so this year
// is the year of the UTC day.

/** The months as a page writes them. */
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'] as const;

/** `day`, written as 2026-09-30, as a page writes it: 30 Sep, or 30 Sep 2026 in another year. */
export function pageDay(day: string): string {
    const at = new Date(`${day}T00:00:00Z`);
    const written = `${at.getUTCDate()} ${MONTHS[at.getUTCMonth()] ?? '(no such month)'}`;
    const year = at.getUTCFullYear();
    return year === new Date().getUTCFullYear() ? written : `${written} ${year}`;
}

/** The line of Home and of the accounts list that names the day of the balances, today, so without a year. */
export const BALANCES_LINE = new RegExp(`^Balances at the end of [1-9]\\d? (${MONTHS.join('|')})\\.$`);
