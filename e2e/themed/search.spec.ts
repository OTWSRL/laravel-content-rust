import { expect, test } from '@playwright/test';

test('a visitor finds what is written with the keyboard alone, and sees where it says so', async ({ page }) => {
    await page.goto('/about');
    const field = page.getByRole('search').getByRole('searchbox', { name: 'Search' });
    await field.focus();
    // Two words, one of them not to its end.
    await page.keyboard.type('RYE wat');
    await page.keyboard.press('Enter');

    await expect(page).toHaveURL('/search?s=RYE+wat');
    await expect(page).toHaveTitle(/^Search results for \u201cRYE wat\u201d/);
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Search results for \u201cRYE wat\u201d');
    // The words are there to go on from.
    await expect(field).toHaveValue('RYE wat');
    const found = page.getByRole('main').getByRole('article');
    // The one that has a word of it in its title comes first.
    await expect(found.first().getByRole('link')).toHaveText('A rye loaf that keeps for a week');
    await expect(found.first().locator('mark').filter({ hasText: /^Rye$/ })).not.toHaveCount(0);
    await expect(found.first().locator('mark').filter({ hasText: /^water$/ })).not.toHaveCount(0);

    await found.first().getByRole('link').click();
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('A rye loaf that keeps for a week');
    // Back is where one was.
    await page.goBack();
    await expect(field).toHaveValue('RYE wat');
    await expect(found.first().getByRole('link')).toBeVisible();
});

test('what was found goes on from page to page, and every page has another ten', async ({ page }) => {
    await page.goto('/search?s=the');
    const titles = page.getByRole('main').getByRole('article').getByRole('link');
    const count = page.getByRole('main').getByText(/^\d+ results$/);
    const all = Number.parseInt((await count.textContent()) ?? '', 10);
    const first = await titles.allTextContents();
    expect(first).toHaveLength(10);
    await page.getByRole('link', { name: 'Next page' }).click();
    await expect(page).toHaveURL('/search?s=the&page=2');
    const second = await titles.allTextContents();
    expect(second).toHaveLength(Math.min(10, all - 10));
    expect(second.filter((title) => first.includes(title))).toEqual([]);
    await page.getByRole('link', { name: 'Previous page' }).click();
    await expect(page).toHaveURL('/search?s=the');
});

test('whatever is typed is a text, and a visitor is told where nothing has it', async ({ page }) => {
    const said: string[] = [];
    page.on('dialog', (dialog) => {
        said.push(dialog.message());
        void dialog.dismiss();
    });
    const typed = '"><img src=x onerror=alert(1)> </title><script>alert(2)</script>';
    await page.goto('/search');
    const field = page.getByRole('searchbox', { name: 'Search' });
    await field.fill(typed);
    await page.getByRole('button', { name: 'Search' }).click();
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(`Search results for \u201c${typed}\u201d`);
    await expect(field).toHaveValue(typed);
    await expect(page.getByRole('main')).toContainText('Nothing has all of these words.');
    expect(said).toEqual([]);
});
