import { expect, test, type Page } from '@playwright/test';
import { signIn } from './helpers';

/** No other engine's run gives this name. The slugs that the package makes of titles end with it. */
const run = Date.now().toString(36);

/** Publishes a page titled `title`, under the page `parent` when there is one, and is told where it is. */
async function publish(page: Page, title: string, parent?: string) {
    await page.goto('/admin/pages/new');
    await page.getByRole('textbox', { name: 'Title (required)' }).fill(title);
    if (parent) {
        await under(page, parent);
    }
    await page.getByRole('button', { name: 'Publish', exact: true }).click();
    await expect(page.getByRole('status')).toContainText('Page published.');
}

async function under(page: Page, parent: string) {
    await page.getByRole('combobox', { name: 'Parent' }).selectOption({ label: parent });
}

const viewed = (page: Page) => page.getByRole('status').getByRole('link', { name: 'View page' });

test('a page is seen under the page above it, and is sent there from where it was', async ({ page }) => {
    await signIn(page, 'editor@example.test');
    const [about, contact, team] = [`About ${run}`, `Contact ${run}`, `Team ${run}`];
    await publish(page, about);
    await publish(page, contact);
    await publish(page, team, about);
    await expect(viewed(page)).toHaveAttribute('href', `/about-${run}/team-${run}`);

    // From its row, where the site's menu has it under the other one too.
    await page.goto(`/admin/pages?s=${encodeURIComponent(team)}`);
    const row = page.getByRole('row').filter({ hasText: team });
    await row.hover();
    await row.getByRole('link', { name: `View “${team}”` }).click();
    await expect(page).toHaveURL(`/about-${run}/team-${run}`);
    await expect(page.getByRole('heading', { level: 1, name: team })).toBeVisible();
    await page.goto('/');
    await page
        .getByRole('listitem')
        .filter({ hasText: about })
        .getByRole('listitem')
        .getByRole('link', { name: team })
        .click();
    await expect(page).toHaveURL(`/about-${run}/team-${run}`);

    // Moved, it is at its new address, and its old one leads there.
    await page.goto(`/admin/pages?s=${encodeURIComponent(team)}`);
    await page.getByRole('link', { name: `Edit ${team}` }).click();
    await under(page, contact);
    await page.getByRole('button', { name: 'Update', exact: true }).click();
    await expect(viewed(page)).toHaveAttribute('href', `/contact-${run}/team-${run}`);
    await page.goto(`/about-${run}/team-${run}`);
    await expect(page).toHaveURL(`/contact-${run}/team-${run}`);
    await expect(page.getByRole('heading', { level: 1, name: team })).toBeVisible();

    // In the Trash it is at neither, and nothing published is left for the next test.
    await page.goto(`/admin/pages?s=${run}`);
    await page.getByRole('checkbox', { name: 'Select all' }).first().check();
    await page.getByLabel('Select bulk action').selectOption({ label: 'Move to Trash' });
    await page.getByRole('button', { name: 'Apply' }).click();
    await expect(page.getByRole('status')).toHaveText('3 pages moved to the Trash.');
    for (const address of [`/contact-${run}/team-${run}`, `/about-${run}/team-${run}`, `/contact-${run}`]) {
        expect((await page.request.get(address)).status()).toBe(404);
    }
});
