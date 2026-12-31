import { expect, test, type Page } from '@playwright/test';
import { signIn } from './helpers';

/** "Date" at the head of the two lists, which begins with the latest as in WordPress. */

/** No other engine's run gives these names. */
const run = Date.now().toString(36);
/** In the order they are added in, which isn't the one of their names. */
const added = ['b', 'c', 'a'].map((name) => `${name} dated ${run}`);

/** Adds a draft of each name, one after the other, and opens the list of them. */
async function open(page: Page, kind: 'posts' | 'pages') {
    await signIn(page, 'editor@example.test');
    await page.goto(`/admin/${kind}`);
    await page.evaluate(
        async ([kind, titles]) => {
            const token = decodeURIComponent(/XSRF-TOKEN=([^;]+)/.exec(document.cookie)?.[1] ?? '');
            for (const title of titles) {
                const body = new URLSearchParams({ 'values[title]': title, 'values[status]': 'draft' });
                await fetch(`/admin/${kind}`, { method: 'POST', headers: { 'X-XSRF-TOKEN': token }, body });
            }
        },
        [kind, added] as const,
    );
    await page.goto(`/admin/${kind}?s=${run}`);
}

const names = (page: Page) => page.locator('.wp-list-table .row-title');
const latestFirst = [...added].reverse();

test('the posts open with the latest first, and the first click on "Date" turns them round', async ({ page }) => {
    await open(page, 'posts');
    const date = page.getByRole('columnheader', { name: 'Date' });
    await expect(names(page)).toHaveText(latestFirst);
    await expect(date).toHaveAttribute('aria-sort', 'descending');

    await date.getByRole('link').click();
    await expect(page).toHaveURL(`/admin/posts?s=${run}&orderby=date&order=asc`);
    await expect(names(page)).toHaveText(added);
    await expect(date).toHaveAttribute('aria-sort', 'ascending');

    // From another column, "Date" begins with the latest again, by keyboard too.
    await page.getByRole('columnheader', { name: 'Title' }).getByRole('link').click();
    await expect(names(page)).toHaveText([...added].sort());
    await expect(date).not.toHaveAttribute('aria-sort');
    await expect(date.getByRole('link')).toHaveAccessibleName('Date Sort descending.');
    await date.getByRole('link').focus();
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(`/admin/posts?s=${run}&orderby=date&order=desc`);
    await expect(names(page)).toHaveText(latestFirst);
});

test('one click on "Date" shows the pages with the latest first, and the second with the oldest', async ({ page }) => {
    await open(page, 'pages');
    const date = page.getByRole('columnheader', { name: 'Date' });
    await expect(names(page)).toHaveCount(added.length);
    await expect(date).not.toHaveAttribute('aria-sort');
    await expect(date.getByRole('link')).toHaveAccessibleName('Date Sort descending.');

    await date.getByRole('link').click();
    await expect(page).toHaveURL(`/admin/pages?s=${run}&orderby=date&order=desc`);
    await expect(names(page)).toHaveText(latestFirst);
    await expect(date).toHaveAttribute('aria-sort', 'descending');

    await date.getByRole('link').focus();
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(`/admin/pages?s=${run}&orderby=date&order=asc`);
    await expect(names(page)).toHaveText(added);
});
