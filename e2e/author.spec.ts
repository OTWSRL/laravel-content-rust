import { expect, test, type Page } from '@playwright/test';
import { PASSWORD } from '../playwright.config';
import { signIn } from './helpers';

/** The row of the list of posts with this title. */
const row = (page: Page, title: string) => page.locator('.wp-list-table tbody tr', { hasText: title });

async function writes(page: Page, title: string) {
    await page.goto('/admin/posts/new');
    await page.getByLabel('Title', { exact: true }).fill(title);
    await page.getByRole('button', { name: 'Save Draft' }).click();
    await expect(page.getByRole('status')).toBeVisible();
}

test('an editor gives a post to somebody else, and what is left goes with whoever wrote it, or to whoever is chosen', async ({ page }) => {
    // Another run of this test, in another browser, has names of its own.
    const run = `${Date.now()}`;
    const [name, email] = [`Pat ${run}`, `pat-${run}@example.test`];
    const [first, second] = [`Minutes ${run}`, `Agenda ${run}`];
    await signIn(page, 'admin@example.test');
    await page.goto('/admin/users/new');
    await page.getByLabel('Name').fill(name);
    await page.getByLabel('Email').fill(email);
    await page.locator('#field-role').selectOption('author');
    await page.locator('#field-password').fill(PASSWORD);
    await page.getByRole('button', { name: 'Add User' }).click();
    await expect(page.getByRole('status')).toHaveText('User added.');

    // Whoever writes only their own has no choice.
    await signIn(page, email);
    await writes(page, first);
    await writes(page, second);
    await page.goto('/admin/posts');
    await row(page, first).getByRole('link', { name: first }).first().click();
    await expect(page.locator('#field-author')).toHaveValue(name);
    await expect(page.locator('#field-author')).toBeDisabled();
    await expect(page.locator('#field-author_id')).toHaveCount(0);

    // The box holds the author alone, and a search finds those who write.
    await signIn(page, 'editor@example.test');
    await page.goto('/admin/posts');
    await row(page, first).getByRole('link', { name: first }).first().click();
    const box = page.locator('#field-author_id');
    await expect(box.locator('option')).toHaveText([name]);
    const search = page.getByRole('searchbox', { name: 'Search Author' });
    await search.fill('Subscriber');
    await expect(page.locator('.admin-lookup-said')).toHaveText('Nothing found.');
    await search.fill('art a');
    await expect(page.locator('.admin-lookup-said')).toHaveText('1 found.');
    await box.selectOption({ label: 'Art Author' });
    await page.getByRole('button', { name: 'Save Draft' }).click();
    await expect(page.getByRole('status')).toBeVisible();
    await page.goto('/admin/posts');
    await expect(row(page, first)).toContainText('Art Author');
    await expect(row(page, second)).toContainText(name);

    // She is deleted, and the other one goes to somebody who is chosen.
    await signIn(page, 'admin@example.test');
    await page.goto(`/admin/users?s=pat-${run}`);
    const hers = page.locator('.wp-list-table tbody tr', { hasText: name });
    await hers.hover();
    await hers.getByRole('button', { name: 'Delete' }).click();
    const content = page.locator('#wpbody-content');
    await expect(content).toContainText('Content owned by this user');
    await expect(content).toContainText('1 post');
    await page.getByLabel('Give it to').selectOption({ label: 'Cy Contributor (contributor@example.test)' });
    await page.getByRole('button', { name: 'Confirm Deletion' }).click();
    await expect(page.getByRole('status')).toHaveText('1 user deleted. 1 item was given to Cy Contributor.');
    await page.goto('/admin/posts');
    await expect(row(page, first)).toContainText('Art Author');
    await expect(row(page, second)).toContainText('Cy Contributor');
});
