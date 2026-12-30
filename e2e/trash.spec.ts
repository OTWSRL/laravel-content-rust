import { expect, test, type Page } from '@playwright/test';
import { signIn } from './helpers';

/** Names that no other test, and no other engine's run of the same one, gives. */
const named = (name: string) => `${name} ${Date.now().toString(36)}`;

/** The entry's own title: a box of another package has one too. */
const titleOf = (page: Page) => page.getByRole('textbox', { name: 'Title (required)' });

/** Adds a post, or a page, and opens its form. */
async function add(page: Page, kind: 'post' | 'page', title: string) {
    await page.goto(`/admin/${kind}s/new`);
    await titleOf(page).fill(title);
    await page.getByRole('button', { name: 'Publish', exact: true }).click();
    await expect(page.getByRole('status')).toHaveText(/^(Post|Page) published\./);
    await page.goto(`/admin/${kind}s?s=${encodeURIComponent(title)}`);
    await page.getByRole('link', { name: `Edit ${title}` }).click();
    await expect(titleOf(page)).toHaveValue(title);
}

for (const kind of ['post', 'page'] as const) {
    test(`a ${kind} is moved to the Trash from its form and from its row, and is restored`, async ({ page }) => {
        await signIn(page, 'editor@example.test');
        const title = named(`Off the ${kind}s`);
        const row = page.getByRole('row').filter({ hasText: title });
        await add(page, kind, title);

        await page.getByRole('button', { name: 'Move to Trash' }).click();
        await expect(page).toHaveURL(new RegExp(`/admin/${kind}s$`));
        await expect(page.getByRole('status')).toHaveText(`1 ${kind} moved to the Trash.`);
        await expect(row).toHaveCount(0);

        await page.goto(`/admin/${kind}s?view=trash`);
        await expect(row).toHaveCount(1);
        await expect(row.getByRole('button', { name: 'Move to Trash' })).toHaveCount(0);
        await row.getByRole('checkbox').check();
        await page.getByLabel('Select bulk action').selectOption({ label: 'Restore' });
        await page.getByRole('button', { name: 'Apply' }).click();
        await expect(page.getByRole('status')).toHaveText(`1 ${kind} restored from the Trash.`);

        await page.goto(`/admin/${kind}s?s=${encodeURIComponent(title)}`);
        await row.hover();
        await row.getByRole('button', { name: 'Move to Trash' }).click();
        await expect(page.getByRole('status')).toHaveText(`1 ${kind} moved to the Trash.`);
        await expect(row).toHaveCount(0);
    });
}

test('the form of a new post has nothing to move, and whoever may not move a post is not offered it', async ({ page }) => {
    await signIn(page, 'editor@example.test');
    await page.goto('/admin/posts/new');
    await expect(titleOf(page)).toBeVisible();
    await expect(page.getByRole('button', { name: 'Move to Trash' })).toHaveCount(0);
    const title = named('Published by the editor');
    await titleOf(page).fill(title);
    await page.getByLabel('Status').selectOption({ label: 'Published' });
    await page.getByRole('button', { name: 'Publish', exact: true }).click();
    await expect(page.getByRole('status')).toHaveText(/^(Post|Page) published\./);

    await signIn(page, 'author@example.test');
    await page.goto(`/admin/posts?s=${encodeURIComponent(title)}`);
    const row = page.getByRole('row').filter({ hasText: title });
    await expect(row).toHaveCount(1);
    await expect(row.getByRole('button', { name: 'Move to Trash' })).toHaveCount(0);
    await expect(row.getByRole('checkbox')).toHaveCount(0);

    // Nothing stays on the site, as other tests expect to find it.
    await signIn(page, 'editor@example.test');
    await page.goto(`/admin/posts?s=${encodeURIComponent(title)}`);
    await row.hover();
    await row.getByRole('button', { name: 'Move to Trash' }).click();
    await expect(page.getByRole('status')).toHaveText('1 post moved to the Trash.');
});
