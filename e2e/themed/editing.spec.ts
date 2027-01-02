import { expect, test, type Browser, type Page } from '@playwright/test';
import { beginnings, signIn } from '../helpers';

/** No other engine's run gives these names. The slugs that are made of titles end with it. */
const run = Date.now().toString(36);

const titleOf = (page: Page) => page.getByRole('textbox', { name: 'Title (required)' });
const said = (page: Page) => page.getByRole('status');
const heading = (page: Page, name: string) => page.getByRole('heading', { level: 1, name, exact: true });
const wayToTheForm = (page: Page) => page.getByRole('link', { name: 'Edit', exact: true });
const choice = (page: Page, name: string) => page.getByRole('combobox', { name, exact: true });
const accentColor = (page: Page) => page.getByRole('textbox', { name: 'Accent color (required)', exact: true });

/** Somebody who was never here. */
async function visitor(browser: Browser, baseURL: string | undefined): Promise<Page> {
    return (await browser.newContext({ baseURL })).newPage();
}

/** Adds a post titled `title`, publishes it, and follows the link to it. */
async function publish(page: Page, title: string) {
    await page.goto('/admin/posts/new');
    await titleOf(page).fill(title);
    await page.getByRole('button', { name: 'Publish', exact: true }).click();
    await said(page).getByRole('link', { name: 'View post' }).click();
    await expect(heading(page, title)).toBeVisible();
}

/** Changes the settings of the screen, and saves them. */
async function change(page: Page, screen: string, how: () => Promise<void>) {
    await page.goto(screen);
    await how();
    await page.getByRole('button', { name: 'Save Changes' }).click();
    await expect(page.getByText('Settings saved.')).toBeVisible();
}

test('a visitor sees each change of a post at once, and its page leads back to the form', async ({ page, browser, baseURL }) => {
    await signIn(page, 'editor@example.test');
    const title = `A new loaf ${run}`;
    await publish(page, title);
    const address = new URL(page.url()).pathname;
    expect(address).toBe(`/blog/a-new-loaf-${run}`);

    const reader = await visitor(browser, baseURL);
    await reader.goto(address);
    await expect(heading(reader, title)).toBeVisible();
    await expect(wayToTheForm(reader)).toHaveCount(0);
    await reader.goto('/');
    await expect(reader.getByRole('link', { name: title })).toBeVisible();
    await reader.goto(`/search?s=new+loaf+${run}`);
    await expect(reader.getByRole('link', { name: title })).toBeVisible();

    await wayToTheForm(page).click();
    await expect(titleOf(page)).toHaveValue(title);
    await titleOf(page).fill(`${title}, with seeds`);
    await page.getByRole('button', { name: 'Update', exact: true }).click();
    await expect(said(page)).toContainText('Post updated.');
    for (const list of [`/search?s=seeds+${run}`, '/']) {
        await reader.goto(list);
        await expect(reader.getByRole('link', { name: `${title}, with seeds` })).toBeVisible();
    }

    await page.getByRole('link', { name: 'Move to Trash' }).or(page.getByRole('button', { name: 'Move to Trash' })).click();
    await expect(page).toHaveURL(/\/admin\/posts(\?|$)/);
    for (const list of [`/search?s=seeds+${run}`, '/']) {
        await reader.goto(list);
        await expect(reader.getByRole('link', { name: `${title}, with seeds` })).toHaveCount(0);
    }
    expect((await reader.goto(address))?.status()).toBe(404);
    await expect(heading(reader, 'Page not found')).toBeVisible();
    await reader.context().close();
});

test('a preview shows what is typed in the looks of the site, and nobody else sees it', async ({ page, browser, baseURL }) => {
    await signIn(page, 'editor@example.test');
    await page.goto('/admin/posts?s=Hello');
    await page.getByRole('link', { name: 'Edit Hello', exact: true }).click();
    await expect(titleOf(page)).toHaveValue('Hello');
    await titleOf(page).fill(`Hello again ${run}`);
    const [preview] = await Promise.all([
        page.waitForEvent('popup'),
        page.getByRole('button', { name: /^Preview/ }).click(),
    ]);
    await expect(heading(preview, `Hello again ${run}`)).toBeVisible();
    await expect(preview.getByRole('navigation', { name: 'Menu' })).toBeVisible();

    const reader = await visitor(browser, baseURL);
    await reader.goto('/blog/hello');
    await expect(heading(reader, 'Hello')).toBeVisible();
    await reader.context().close();
});

test('the name of the site and the colour of its theme are chosen in the admin', async ({ page, browser, baseURL }) => {
    await signIn(page, 'admin@example.test');
    const reader = await visitor(browser, baseURL);
    const accent = () => reader.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--accent').trim());
    await reader.goto('/');
    const before = await accent();

    await page.goto('/admin');
    const menu = page.getByRole('navigation', { name: 'Main menu' });
    await menu.getByRole('link', { name: 'Appearance' }).click();
    await expect(page).toHaveURL('/admin/settings/theme');
    await change(page, '/admin/settings/theme', async () => {
        await page.getByLabel('Site title').fill(`The Bakery ${run}`);
        await accentColor(page).fill('#a03060');
        await page.getByLabel('Text at the foot of each page').fill('12 Mill Lane');
    });
    await reader.reload();
    await expect(reader.getByRole('banner').getByRole('link', { name: `The Bakery ${run}` })).toBeVisible();
    await expect(reader.getByRole('contentinfo')).toContainText('12 Mill Lane');
    expect(await accent()).toBe('#a03060');

    await change(page, '/admin/settings/theme', async () => {
        await page.getByLabel('Site title').fill('');
        await accentColor(page).fill(before);
        await page.getByLabel('Text at the foot of each page').fill('');
    });
    await reader.reload();
    await expect(reader.getByRole('contentinfo')).not.toContainText('12 Mill Lane');
    await reader.context().close();
});

test('a page is put at the front, and the posts on another one', async ({ page, browser, baseURL }) => {
    await signIn(page, 'admin@example.test');
    const reader = await visitor(browser, baseURL);
    await reader.goto('/');
    await expect(heading(reader, 'Latest posts')).toBeVisible();
    await change(page, '/admin/settings/reading', async () => {
        await choice(page, 'Your homepage displays (required)').selectOption({ label: 'A page' });
        await choice(page, 'Homepage (required)').selectOption({ label: 'About' });
        await choice(page, 'Posts page').selectOption({ label: 'Legal notice' });
    });
    await reader.reload();
    await expect(heading(reader, 'About')).toBeVisible();
    await reader.goto('/legal-notice');
    await expect(reader.getByRole('link', { name: 'Older posts' })).toBeVisible();

    await change(page, '/admin/settings/reading', async () => {
        await choice(page, 'Your homepage displays (required)').selectOption({ label: 'Your latest posts' });
    });
    await reader.goto('/');
    await expect(heading(reader, 'Latest posts')).toBeVisible();
    await reader.context().close();
});

test('a page is given another template', async ({ page }) => {
    await signIn(page, 'editor@example.test');
    const width = () => page.locator('main').evaluate((main) => main.getBoundingClientRect().width);
    const choose = async (template: string) => {
        await page.goto('/legal-notice');
        await wayToTheForm(page).click();
        await choice(page, 'Template (required)').selectOption({ label: template });
        await page.getByRole('button', { name: 'Update', exact: true }).click();
        await said(page).getByRole('link', { name: 'View page' }).click();
        await expect(heading(page, 'Legal notice')).toBeVisible();
    };
    await page.goto('/legal-notice');
    const before = await width();
    await choose('Full width');
    expect(await width()).toBeGreaterThan(before);
    const [head, text, foot] = await beginnings(page);
    expect([head, foot]).toEqual([text, text]);
    await choose('Default template');
    expect(await width()).toBe(before);
});
