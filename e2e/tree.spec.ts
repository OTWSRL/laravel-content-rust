import { expect, test, type Page } from '@playwright/test';
import { signIn } from './helpers';

/** The list of pages, each page under its own one, over the end of a page of the list. */

/** No other engine's run gives these names. */
const run = Date.now().toString(36);
const [handbook, team] = [`Handbook ${run}`, `Team ${run}`];
const PER_PAGE = 20;
const chapters = Array.from({ length: PER_PAGE + 4 }, (_, at) => `Chapter ${String(at).padStart(2, '0')} ${run}`);

/** Adds pages as the form does, before every other page, and answers their ids. */
async function add(page: Page, titles: string[], parent = ''): Promise<string[]> {
    return page.evaluate(
        async ([titles, parent]) => {
            const token = decodeURIComponent(/XSRF-TOKEN=([^;]+)/.exec(document.cookie)?.[1] ?? '');
            const ids: string[] = [];
            for (const title of titles) {
                const sent = { title, parent, menu_order: '-9', status: 'draft' };
                const body = new URLSearchParams(Object.entries(sent).map(([key, value]) => [`values[${key}]`, value]));
                const answer = await fetch('/admin/pages', { method: 'POST', headers: { 'X-XSRF-TOKEN': token }, body });
                ids.push(/pages\/(\d+)\/edit/.exec(answer.url)?.[1] ?? '');
            }

            return ids;
        },
        [titles, parent] as const,
    );
}

const rows = (page: Page) => page.locator('tbody tr');

/** Does `action` to every row of the page that has a box. */
async function all(page: Page, action: string) {
    await page.getByRole('checkbox', { name: 'Select all' }).first().check();
    await page.getByLabel('Select bulk action').selectOption({ label: action });
    await page.getByRole('button', { name: 'Apply' }).click();
    await expect(page.getByRole('status')).toContainText(/moved to the Trash|deleted/);
}

test('the pages stand under each other, and an action is done to the rows of this page alone', async ({ page }) => {
    page.on('dialog', (dialog) => dialog.accept());
    await signIn(page, 'editor@example.test');
    await page.goto('/admin/pages');
    const [top] = await add(page, [handbook]);
    expect(top).toMatch(/^\d+$/);
    const [under] = await add(page, [team], top);
    await add(page, chapters, under);

    await page.goto('/admin/pages');
    await expect(rows(page).nth(0).locator('strong')).toContainText(handbook);
    await expect(rows(page).nth(1).locator('strong')).toContainText(`— ${team}`);
    await expect(rows(page).nth(1).locator('strong')).toContainText(`, child of ${handbook}`);
    await expect(rows(page).nth(2).locator('strong')).toContainText(`— — ${chapters[0]}`);
    await expect(rows(page)).toHaveCount(PER_PAGE);

    // The branch goes on under both, which are there to say where one is.
    await page.getByRole('link', { name: 'Next page' }).first().click();
    await expect(page).toHaveURL(/paged=2/);
    await expect(rows(page).nth(0)).toContainText(`${handbook} (from an earlier page)`);
    await expect(rows(page).nth(1)).toContainText(`— ${team}, child of ${handbook} (from an earlier page)`);
    await expect(rows(page).nth(2).locator('strong')).toContainText(`${chapters[PER_PAGE - 2]}`);
    for (const above of [0, 1]) {
        await expect(rows(page).nth(above).getByRole('checkbox')).toHaveCount(0);
        await expect(rows(page).nth(above).getByRole('button', { name: 'Trash' })).toHaveCount(0);
    }

    // Small, nothing is wider than the screen.
    await page.setViewportSize({ width: 360, height: 740 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
    await expect(rows(page).nth(2).getByRole('link', { name: `Edit ${chapters[PER_PAGE - 2]}` })).toBeInViewport();
    await page.setViewportSize({ width: 1280, height: 900 });

    // "Select all" with the keyboard, and the action: this page's own rows go, those above stay.
    await page.getByRole('checkbox', { name: 'Select all' }).first().focus();
    await page.keyboard.press('Space');
    const count = await page.locator('tbody input[type=checkbox]:checked').count();
    expect(count).toBe((await rows(page).count()) - 2);
    await page.getByLabel('Select bulk action').selectOption({ label: 'Move to Trash' });
    await page.getByRole('button', { name: 'Apply' }).click();
    await expect(page.getByRole('status')).toHaveText(`${count} pages moved to the Trash.`);
    await page.goto('/admin/pages');
    await expect(rows(page).nth(0).locator('strong')).toContainText(handbook);
    await expect(rows(page).nth(1).locator('strong')).toContainText(`— ${team}`);

    // Without the two above, what is under them is at the top.
    for (const title of [handbook, team]) {
        await page.getByRole('checkbox', { name: `Select ${title}`, exact: true }).check();
    }
    await page.getByLabel('Select bulk action').selectOption({ label: 'Move to Trash' });
    await page.getByRole('button', { name: 'Apply' }).click();
    await expect(page.getByRole('status')).toHaveText('2 pages moved to the Trash.');
    await expect(rows(page).nth(0).locator('strong')).toHaveText(new RegExp(`^${chapters[0]}`));
    // Nothing is left for the next test, neither in the Trash: it is a tree by the order numbers too.
    await page.goto(`/admin/pages?s=${run}`);
    await all(page, 'Move to Trash');
    for (let left = 1; left > 0; ) {
        await page.goto(`/admin/pages?view=trash&s=${run}`);
        left = await rows(page).getByRole('checkbox').count();
        if (left > 0) await all(page, 'Delete permanently');
    }
});
