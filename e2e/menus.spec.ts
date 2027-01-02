import { expect, test, type Page } from '@playwright/test';
import { barriers, deleteMenus, signIn, visitor } from './helpers';

/** Appearance → Menus on a site that draws its pages itself, and shows menus at two places (`site/src/app.rs`). */

const SCREEN = '/admin/nav-menus';
/** No other engine's run gives this name. */
const run = Date.now().toString(36);

const notice = (page: Page) => page.locator('#wpbody-content .notice');
const press = (page: Page, name: string) => page.getByRole('button', { name, exact: true }).click();
const open = (page: Page, box: string) => page.locator('summary', { hasText: box }).click();

async function create(page: Page, menu: string) {
    await page.getByLabel('Menu Name').fill(menu);
    await press(page, 'Create Menu');
    await expect(notice(page)).toHaveText(`“${menu}” has been created.`);
}

/** Adds an address, or a heading where there is none, `level` steps in. */
async function link(page: Page, text: string, address: string, level = 0) {
    await page.getByLabel('URL', { exact: true }).fill(address);
    await page.getByLabel('Link Text').fill(text);
    await page.getByLabel('Link Text').press('Enter');
    const added = page.getByRole('button', { name: `Edit ${text} (` });
    for (let one = 0; one < level; one += 1) await added.press('ArrowRight');
}

test.afterEach(({ browser, baseURL }) => deleteMenus(browser, baseURL));

test('each place is given its menu, and every page of the site shows both', async ({ page, browser, baseURL }) => {
    page.on('dialog', (dialog) => dialog.accept());
    await signIn(page, 'admin@example.test');
    const bakery = `Bakery ${run}`;
    await page.goto('/admin/pages/new');
    await page.getByRole('textbox', { name: 'Title (required)' }).fill(bakery);
    await press(page, 'Publish');
    await expect(page.getByRole('status')).toContainText('Page published.');

    await page.goto(`${SCREEN}/locations`);
    await expect(page.getByText('There is no menu yet.')).toBeVisible();
    await page.goto(`${SCREEN}?menu=0`);
    await open(page, 'Custom Links');
    await link(page, 'Start', '/');
    await link(page, 'More', '');
    await link(page, 'Bread', 'https://example.org/bread', 1);
    await link(page, 'Rye', 'https://example.org/bread/rye', 2);
    await open(page, 'Pages');
    await page.getByRole('checkbox', { name: bakery }).check();
    await page.locator('details[open]').getByRole('button', { name: 'Add to Menu' }).click();
    await create(page, 'Main');
    await page.goto(`${SCREEN}?menu=0`);
    await open(page, 'Custom Links');
    await link(page, 'Write to us', 'mailto:baker@example.org');
    await create(page, 'Small print');

    await page.getByRole('link', { name: 'Manage Locations' }).click();
    await expect(page.getByText('This site has 2 places for menus.')).toBeVisible();
    expect(await barriers(page)).toEqual([]);
    await page.getByLabel('Top of each page').selectOption('Main');
    await page.getByLabel('Foot of each page').selectOption('Small print');
    await press(page, 'Save Changes');
    await expect(notice(page)).toHaveText('Menu locations updated.');
    await expect(page.getByLabel('Top of each page').locator('option:checked')).toHaveText('Main');

    const reader = await visitor(browser, baseURL);
    const top = reader.getByRole('navigation', { name: 'Top' });
    const foot = reader.getByRole('navigation', { name: 'Foot' });
    const current = top.locator('[aria-current=page]');
    await reader.goto('/');
    await expect(top.getByRole('listitem')).toHaveText(['Start', 'MoreBreadRye', 'BreadRye', 'Rye', bakery]);
    await expect(top.getByRole('link')).toHaveText(['Start', 'Bread', 'Rye', bakery]);
    await expect(current).toHaveText(['Start']);
    await expect(foot.getByRole('link')).toHaveAttribute('href', 'mailto:baker@example.org');
    await top.getByRole('link', { name: bakery }).click();
    await expect(reader.getByRole('heading', { level: 1, name: bakery })).toBeVisible();
    await expect(current).toHaveText([bakery]);
    await expect(foot).toBeVisible();

    // A place is taken from one menu and given to another from that one's own page.
    await page.getByRole('row').filter({ hasText: 'Foot of each page' }).getByRole('link', { name: 'Use new menu' }).click();
    await expect(page.getByRole('checkbox', { name: 'Foot of each page' })).toBeChecked();
    await expect(page.getByText('(Currently set to: Small print)')).toBeVisible();
    await create(page, 'Empty');
    await reader.reload();
    await expect(top).toBeVisible();
    await expect(foot).toHaveCount(0);

    await page.setViewportSize({ width: 360, height: 740 });
    await page.goto(`${SCREEN}/locations`);
    await expect(page.getByLabel('Foot of each page')).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
    expect(await barriers(page)).toEqual([]);

    // With a menu goes what it showed.
    await page.goto(SCREEN);
    await page.getByLabel('Select a menu to edit:').selectOption('Main (Top of each page)');
    await press(page, 'Select');
    await expect(page.getByLabel('Menu Name')).toHaveValue('Main');
    await press(page, 'Delete Menu');
    await expect(notice(page)).toHaveText('“Main” has been deleted.');
    await reader.reload();
    await expect(top).toHaveCount(0);
    await reader.context().close();
});
