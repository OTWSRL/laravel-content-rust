import { expect, test, type Page } from '@playwright/test';
import { PASSWORD } from '../playwright.config';
import { signIn } from './helpers';

/** The row of the list of posts with this title. */
const row = (page: Page, title: string) => page.locator('.wp-list-table tbody tr', { hasText: title });

async function writes(page: Page, title: string) {
    await page.goto('/admin/posts/new');
    await page.locator('#field-title').fill(title);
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

test('a post that is given away while somebody types in it keeps their words, and says whose it is by name', async ({ page, browser, baseURL }) => {
    const title = `Given ${Date.now()}`;
    await signIn(page, 'editor@example.test');
    await writes(page, title);
    await page.goto('/admin/posts');
    await row(page, title).getByRole('link', { name: title }).first().click();
    await expect(page.locator('#field-title')).toHaveValue(title);
    const address = new URL(page.url()).pathname;
    const other = await (await browser.newContext({ baseURL })).newPage();
    await signIn(other, 'admin@example.test');
    const chosen = (page: Page) => page.locator('#field-author_id option:checked');
    const gives = async (page: Page, name: string) => {
        const search = page.getByRole('searchbox', { name: 'Search Author' });
        await search.fill(name);
        await search.press('Enter');
        await expect(page.locator('.admin-lookup-said')).toHaveText(/ found\.$/);
        await page.locator('#field-author_id').selectOption({ label: name });
    };
    const saves = async (page: Page) => {
        await page.getByRole('button', { name: 'Save Draft' }).click();
        await expect(page.getByRole('status')).toHaveText('Post draft updated.');
    };
    const refused = page.getByRole('alert').filter({ hasText: "Somebody else saved this post after you opened it, so yours isn't saved yet." });
    const asked: string[] = [];
    page.on('dialog', (dialog) => (asked.push(dialog.message()), void dialog.accept()));

    // Only the other one changes whose it is: that stays, and so does what is typed here.
    await other.goto(address);
    await page.locator('#field-title').fill(`${title}, and more`);
    await gives(other, 'Art Author');
    await saves(other);
    await page.getByRole('button', { name: 'Save Draft' }).click();
    await expect(refused).toBeVisible();
    await expect(page.locator('#field-title')).toHaveValue(`${title}, and more`);
    await expect(chosen(page)).toHaveText('Art Author');
    await saves(page);
    expect(asked).toEqual([]);
    await other.goto(address);
    await expect(other.locator('#field-title')).toHaveValue(`${title}, and more`);
    await expect(chosen(other)).toHaveText('Art Author');

    // Both choose somebody. The box has the name of who was chosen here, and nothing is saved over the other's without a yes.
    await gives(other, 'Eve Editor');
    await saves(other);
    await gives(page, 'Cy Contributor');
    await page.getByRole('button', { name: 'Save Draft' }).click();
    await expect(refused).toBeVisible();
    await expect(chosen(page)).toHaveText('Cy Contributor');
    // Whom the other one chose is there without a search.
    await page.getByRole('searchbox', { name: 'Search Author' }).fill('');
    await expect(page.locator('#field-author_id option', { hasText: 'Eve Editor' })).toHaveCount(1);
    await expect(chosen(page)).toHaveText('Cy Contributor');
    await saves(page);
    expect(asked).toEqual(['Somebody else changed Author as well. Save yours in their place?']);
    await page.goto('/admin/posts');
    await expect(row(page, title)).toContainText('Cy Contributor');
    await other.context().close();
});
