import AxeBuilder from '@axe-core/playwright';
import { expect, type Browser, type Page } from '@playwright/test';
import { PASSWORD } from '../playwright.config';

/** Signs `email` in, whoever the browser was signed in as before. */
export async function signIn(page: Page, email: string) {
    await page.context().clearCookies();
    await page.goto('/admin/login');
    await page.getByLabel('Email Address').fill(email);
    await page.getByLabel('Password', { exact: true }).fill(PASSWORD);
    await page.getByRole('button', { name: 'Log In' }).click();
    await expect(page).not.toHaveURL('/admin/login');
}

/** Somebody who was never here. */
export async function visitor(browser: Browser, baseURL: string | undefined): Promise<Page> {
    return (await browser.newContext({ baseURL })).newPage();
}

/** What on `page` keeps somebody out who doesn't use it as most do: with a screen reader, a keyboard, or poor eyes. */
export async function barriers(page: Page): Promise<string[]> {
    const { violations } = await new AxeBuilder({ page })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'])
        .analyze();

    return violations.map((rule) => `${rule.id}: ${rule.nodes.map((node) => node.target.join(' ')).join(', ')}`);
}

/** Takes every menu off the site, as the next test finds it. */
export async function deleteMenus(browser: Browser, baseURL: string | undefined) {
    const page = await visitor(browser, baseURL);
    page.on('dialog', (dialog) => dialog.accept());
    await signIn(page, 'admin@example.test');
    for (;;) {
        await page.goto('/admin/nav-menus');
        await expect(page.getByLabel('Menu Name')).toBeVisible();
        const gone = page.getByRole('button', { name: 'Delete Menu' });
        if ((await gone.count()) === 0) break;
        await gone.click();
        await expect(page.locator('#wpbody-content .notice')).toContainText('has been deleted.');
    }
    await page.context().close();
}

/** Where the head, the text and the foot of a page of the theme begin, in pixels from the left. */
export const beginnings = (page: Page) =>
    page.evaluate(() =>
        ['header', 'main', 'footer'].map((part) => document.querySelector(`body > ${part}`)!.getBoundingClientRect().left),
    );
