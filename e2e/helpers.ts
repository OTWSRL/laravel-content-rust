import { expect, type Page } from '@playwright/test';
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

/** Where the head, the text and the foot of a page of the theme begin, in pixels from the left. */
export const beginnings = (page: Page) =>
    page.evaluate(() =>
        ['header', 'main', 'footer'].map((part) => document.querySelector(`body > ${part}`)!.getBoundingClientRect().left),
    );
