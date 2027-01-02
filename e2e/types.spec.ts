import { expect, test, type Page } from '@playwright/test';
import { signIn } from './helpers';

/** The types of content that the documentation of the example site brings (`site/src/docs.rs`). */

/** No other engine's run gives these names. The slugs that are made of titles end with it. */
const run = Date.now().toString(36);

const titleOf = (page: Page) => page.getByRole('textbox', { name: 'Title (required)' });
const said = (page: Page) => page.getByRole('status');
const menu = (page: Page) => page.getByRole('navigation', { name: 'Main menu' });
const row = (page: Page, title: string) => page.getByRole('row').filter({ hasText: title });

/** Adds a doc titled `title`, under the doc `parent` when there is one, and publishes it. */
async function publish(page: Page, title: string, parent?: string) {
    await page.goto('/admin/docs/new');
    await titleOf(page).fill(title);
    if (parent) await page.getByRole('combobox', { name: 'Parent' }).selectOption({ label: parent });
    await page.getByRole('button', { name: 'Publish', exact: true }).click();
    await expect(said(page)).toHaveText('Doc published. View doc');
}

/** Opens the form of the doc titled `title` from its row. */
async function edit(page: Page, title: string) {
    await page.goto(`/admin/docs?s=${encodeURIComponent(title)}`);
    await page.getByRole('link', { name: `Edit ${title}` }).click();
    await expect(titleOf(page)).toHaveValue(title);
}

/** Moves every doc of this run to the Trash, and with it off the site. */
async function clear(page: Page, count: number) {
    await page.goto(`/admin/docs?s=${run}`);
    await page.getByRole('checkbox', { name: 'Select all' }).first().check();
    await page.getByLabel('Select bulk action').selectOption({ label: 'Move to Trash' });
    await page.getByRole('button', { name: 'Apply' }).click();
    await expect(said(page)).toHaveText(`${count} ${count === 1 ? 'doc' : 'docs'} moved to the Trash.`);
}

test('a type has a menu, a list and a form, and its entries are seen under each other', async ({ page }) => {
    await signIn(page, 'editor@example.test');
    await page.goto('/admin');
    await menu(page).getByRole('link', { name: 'Docs' }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Docs' })).toBeVisible();
    await menu(page).getByRole('link', { name: 'Add Doc' }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Add Doc' })).toBeVisible();

    const [guides, install, api, again] = [`Guides ${run}`, `Install ${run}`, `Api ${run}`, `Install ${run}`];
    await publish(page, guides);
    await publish(page, api);
    await publish(page, install, guides);
    await expect(said(page).getByRole('link', { name: 'View doc' })).toHaveAttribute('href', `/docs/guides-${run}/install-${run}`);
    // The same name once more, under the other one.
    await publish(page, again, api);
    await said(page).getByRole('link', { name: 'View doc' }).click();
    await expect(page).toHaveURL(`/docs/api-${run}/install-${run}`);
    await expect(page.getByRole('heading', { level: 1, name: again })).toBeVisible();

    // The way to the form is on the page for whoever may edit it, and for nobody else.
    await page.getByRole('link', { name: 'Edit', exact: true }).click();
    await expect(page).toHaveURL(/\/admin\/docs\/\d+\/edit$/);
    await expect(titleOf(page)).toHaveValue(again);
    const visitor = await page.context().browser()!.newPage();
    await visitor.goto(new URL(`/docs/api-${run}/install-${run}`, page.url()).href);
    await expect(visitor.getByRole('heading', { level: 1, name: again })).toBeVisible();
    await expect(visitor.getByRole('link', { name: 'Edit', exact: true })).toHaveCount(0);
    await visitor.close();

    // Another name for the one above is another address for what is under it, and the old one leads there.
    await edit(page, guides);
    await page.getByRole('textbox', { name: 'Slug' }).fill(`handbook-${run}`);
    await page.getByRole('button', { name: 'Update', exact: true }).click();
    await expect(said(page)).toContainText('Doc updated.');
    await page.goto(`/docs/guides-${run}/install-${run}`);
    await expect(page).toHaveURL(`/docs/handbook-${run}/install-${run}`);
    await expect(page.getByRole('heading', { level: 1, name: install })).toBeVisible();
    await clear(page, 4);
});

test('what stands under a draft is not on the site, and its form and its row say why', async ({ page }) => {
    await signIn(page, 'editor@example.test');
    const [above, under] = [`Above ${run}`, `Under ${run}`];
    await publish(page, above);
    await publish(page, under, above);
    const address = `/docs/above-${run}/under-${run}`;
    expect((await page.request.get(address)).status()).toBe(200);

    await edit(page, above);
    await page.getByLabel('Status').selectOption({ label: 'Draft' });
    await page.getByRole('button', { name: 'Update', exact: true }).click();
    await expect(said(page)).toContainText('Doc');
    expect((await page.request.get(address)).status()).toBe(404);
    await edit(page, under);
    await expect(page.getByText(`Not on the site: “${above}” is a draft.`)).toBeVisible();
    await expect(page.getByText('Permalink:')).toHaveCount(0);
    await page.goto(`/admin/docs?s=${encodeURIComponent(under)}`);
    await expect(row(page, under)).toContainText(`“${above}” is a draft`);

    await edit(page, above);
    await page.getByRole('button', { name: 'Publish', exact: true }).click();
    await expect(said(page)).toContainText('Doc published.');
    expect((await page.request.get(address)).status()).toBe(200);
    await clear(page, 2);
});

test('a link that leads nowhere is refused where it is typed, and what was typed stays', async ({ page }) => {
    await signIn(page, 'editor@example.test');
    const title = `Linked ${run}`;
    await page.goto('/admin/docs/new');
    await titleOf(page).fill(title);
    await page.getByRole('tab', { name: 'Text' }).click();
    const text = page.locator('textarea.admin-editor-source');
    await text.fill('<p>See <a href="/docs/nowhere">there</a>.</p>');
    await page.getByRole('button', { name: 'Publish', exact: true }).click();
    await expect(page.getByRole('alert').filter({ hasText: 'The link to /docs/nowhere leads nowhere.' })).toBeVisible();
    await expect(titleOf(page)).toHaveValue(title);
    await expect(text).toHaveValue(/\/docs\/nowhere/);
    await page.goto(`/admin/docs?s=${encodeURIComponent(title)}`);
    await expect(row(page, title)).toHaveCount(0);

    await page.goto('/admin/docs/new');
    await titleOf(page).fill(title);
    await page.getByRole('tab', { name: 'Text' }).click();
    await text.fill('<p>See <a href="/docs/find-by-path">there</a>.</p>');
    await page.getByRole('button', { name: 'Publish', exact: true }).click();
    await expect(said(page)).toHaveText('Doc published. View doc');
    await clear(page, 1);
});

test('what a program writes is read and not changed, but for the box of another package', async ({ page }) => {
    await signIn(page, 'editor@example.test');
    await page.goto('/admin');
    await menu(page).getByRole('link', { name: 'Functions' }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Functions' })).toBeVisible();
    await expect(page.getByRole('link', { name: 'Add Function' })).toHaveCount(0);
    await expect(row(page, 'find_by_path')).toHaveCount(1);
    await expect(page.getByRole('checkbox')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Move to Trash' })).toHaveCount(0);

    await page.getByRole('link', { name: 'Edit find_by_path' }).click();
    const title = page.getByRole('textbox', { name: 'Title', exact: true }).first();
    await expect(title).toHaveValue('find_by_path');
    await expect(title).toBeDisabled();
    await expect(page.getByText('This function is written by a program. It can be read here and not changed.')).toBeVisible();
    await expect(page.getByLabel('Status')).toBeDisabled();
    await expect(page.getByRole('button', { name: 'Move to Trash' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: /^Preview/ })).toHaveText('Preview (opens in a new tab)');

    const listing = page.locator('.postbox').filter({ hasText: 'Search engine listing' });
    const words = `Finds ${run}`;
    await listing.getByRole('textbox', { name: 'Title' }).fill(words);
    await page.getByRole('button', { name: 'Update Function' }).click();
    await expect(said(page)).toContainText('Function updated.');
    await expect(listing.getByRole('textbox', { name: 'Title' })).toHaveValue(words);
    await said(page).getByRole('link', { name: 'View function' }).click();
    await expect(page).toHaveURL('/docs/find-by-path');
    await expect(page).toHaveTitle(words);
    await expect(page.getByRole('heading', { level: 1, name: 'find_by_path' })).toBeVisible();
});

test('the screens of a type are as wide as a telephone', async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 740 });
    await signIn(page, 'editor@example.test');
    for (const address of ['/admin/docs', '/admin/docs/new', '/admin/functions', '/admin/faqs']) {
        await page.goto(address);
        await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
        expect(await page.evaluate(() => document.documentElement.scrollWidth), address).toBeLessThanOrEqual(360);
    }
});
