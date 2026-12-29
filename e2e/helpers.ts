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
