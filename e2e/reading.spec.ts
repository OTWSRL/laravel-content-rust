import { expect, test, type Page } from '@playwright/test';
import { signIn } from './helpers';

const BOX = 'Discourage search engines from indexing this site';

/** What the page of the site that the browser opens tells search engines. */
async function told(page: Page): Promise<string | undefined> {
    const answer = await page.goto('/');

    return answer?.headers()['x-robots-tag'];
}

test('an administrator discourages search engines, and the site says so until they take it back', async ({ page }) => {
    await signIn(page, 'admin@example.test');
    expect(await told(page)).toBeUndefined();

    await page.goto('/admin');
    const menu = page.getByRole('navigation', { name: 'Main menu' });
    await menu.getByRole('link', { name: 'Settings' }).click();
    await expect(page).toHaveURL('/admin/settings/reading');
    await expect(page.getByRole('heading', { level: 1, name: 'Reading' })).toBeVisible();
    await expect(page.getByText('Search engine visibility')).toBeVisible();
    await expect(page.getByText('It is up to search engines to honor this request.')).toBeVisible();
    const box = page.getByRole('checkbox', { name: BOX });
    await expect(box).not.toBeChecked();

    await page.getByText(BOX).click();
    await expect(box).toBeChecked();
    await page.getByRole('button', { name: 'Save Changes' }).click();
    await expect(page.getByText('Settings saved.')).toBeVisible();
    expect(await told(page)).toBe('noindex, nofollow');

    // The Dashboard says so, and leads back.
    await page.goto('/admin');
    await page.getByRole('link', { name: 'Search engines discouraged' }).click();
    await expect(page).toHaveURL('/admin/settings/reading');
    await expect(box).toBeChecked();
    await box.focus();
    await page.keyboard.press('Space');
    await expect(box).not.toBeChecked();
    await page.getByRole('button', { name: 'Save Changes' }).click();
    await expect(page.getByText('Settings saved.')).toBeVisible();
    expect(await told(page)).toBeUndefined();
    await page.goto('/admin');
    // What the site's own program writes is published from the start.
    await expect(page.getByRole('link', { name: 'Published functions' })).toBeVisible();
    await expect(page.getByRole('link', { name: 'Search engines discouraged' })).toHaveCount(0);
});

test('an editor has no such screen', async ({ page }) => {
    await signIn(page, 'editor@example.test');
    await page.goto('/admin');
    const menu = page.getByRole('navigation', { name: 'Main menu' });
    await expect(menu.getByRole('link', { name: 'Posts' })).toBeVisible();
    await expect(menu.getByRole('link', { name: 'Settings' })).toHaveCount(0);
    const answer = await page.goto('/admin/settings/reading');
    expect(answer?.status()).toBe(403);
    await expect(page.getByRole('checkbox', { name: BOX })).toHaveCount(0);
});
