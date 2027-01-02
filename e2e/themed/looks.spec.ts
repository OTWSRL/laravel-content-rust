import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { beginnings } from '../helpers';

/** One of every kind of page that the theme draws. What is on them is in `site/src/written.rs`. */
const PAGES = [
    '/',
    '/?page=2',
    '/blog/everything-a-text-can-hold',
    '/blog/hello',
    '/about',
    '/about/opening-hours',
    '/category/recipes',
    '/tag/sourdough',
    '/docs',
    '/docs/the-big-oven/heat-it-up',
    '/contact',
    '/search',
    '/search?s=the&page=2',
    '/search?s=nothing+of+it',
    '/nowhere',
];

/** What the browser said was wrong while the page was open. */
function complaints(page: Page): string[] {
    const said: string[] = [];
    page.on('pageerror', (error) => said.push(error.message));
    page.on('console', (message) => {
        // An address where nothing is is answered with 404, and the browser writes that down.
        if (message.type() === 'error' && !message.text().includes('404')) said.push(message.text());
    });

    return said;
}

/** How much wider than the window the page is. */
const wider = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth - innerWidth);

/** What stands in the way of somebody on the page that is open. */
async function inTheWay(page: Page): Promise<string[]> {
    const { violations } = await new AxeBuilder({ page })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'])
        .analyze();

    return violations.map((rule) => `${rule.id}: ${rule.nodes.map((node) => node.target.join(' ')).join(', ')}`);
}

/** Which buttons and fields of the page don't have its letters and colours. */
const strangers = (page: Page) =>
    page.evaluate(() => {
        const looks = (of: Element) => {
            const { color, backgroundColor, fontFamily, fontSize } = getComputedStyle(of);

            return [color, backgroundColor, fontFamily, fontSize].join(' ');
        };

        return [...document.querySelectorAll('button, input:not([type="hidden"]), select, textarea')]
            .filter((field) => looks(field) !== looks(document.body))
            .map((field) => `${field.localName}: ${looks(field)}`);
    });

/** Opens the page at `address` in the looks that a new theme begins with, in place of those of this one. */
async function openAsNew(page: Page, address: string) {
    let given = 0;
    await page.route('**/vendor/theme/theme.css*', async (route) => {
        given += 1;
        await route.fulfill({ path: 'stubs/theme/assets/theme.css' });
    });
    await page.goto(address);
    expect(given).toBe(1);
}

for (const colorScheme of ['light', 'dark'] as const) {
    for (const [device, viewport] of [
        ['a desktop', { width: 1280, height: 900 }],
        ['a phone', { width: 360, height: 740 }],
    ] as const) {
        test.describe(`on ${device}, ${colorScheme}`, () => {
            test.use({ colorScheme, viewport });

            test('every kind of page can be used by everybody', async ({ page }) => {
                const said = complaints(page);
                for (const address of PAGES) {
                    await page.goto(address);
                    expect(await inTheWay(page), address).toEqual([]);
                    expect(await strangers(page), address).toEqual([]);
                }
                expect(said).toEqual([]);
            });

            test('so can a form in a new theme', async ({ page }) => {
                await openAsNew(page, '/contact');
                expect(await inTheWay(page)).toEqual([]);
                expect(await strangers(page)).toEqual([]);
            });
        });
    }
}

for (const width of [320, 360, 600, 768, 1024, 1440]) {
    test(`nothing is wider than a window of ${width}`, async ({ page }) => {
        await page.setViewportSize({ width, height: 800 });
        for (const address of PAGES) {
            await page.goto(address);
            expect(await wider(page), address).toBeLessThanOrEqual(0);
        }
        await openAsNew(page, '/contact');
        expect(await wider(page), 'a form in a new theme').toBeLessThanOrEqual(0);
    });
}

for (const width of [1280, 1440]) {
    test(`the head, the text and the foot of a page begin in one line in a window of ${width}`, async ({ page }) => {
        await page.setViewportSize({ width, height: 800 });
        for (const address of PAGES) {
            await page.goto(address);
            const [head, text, foot] = await beginnings(page);
            expect([head, foot], address).toEqual([text, text]);
        }
    });
}

test('in a language from the right everything begins there', async ({ page }) => {
    // The site says the direction of its language in one place, and here it is that of another one.
    await page.route('**/*', async (route) => {
        if (route.request().resourceType() !== 'document') return route.continue();
        const answer = await route.fetch();
        const body = (await answer.text()).replace('<html lang="en" dir="ltr">', '<html lang="ar" dir="rtl">');

        return route.fulfill({ response: answer, body });
    });
    for (const width of [360, 1280]) {
        await page.setViewportSize({ width, height: 800 });
        for (const address of PAGES) {
            await page.goto(address);
            expect(await page.evaluate(() => getComputedStyle(document.body).direction), address).toBe('rtl');
            expect(await wider(page), address).toBeLessThanOrEqual(0);
            // The name of the site stands at the beginning of the line.
            const left = await page.locator('.title').evaluate((title) => {
                const [its, line] = [title.getBoundingClientRect(), title.parentElement!.getBoundingClientRect()];

                return line.right - its.right;
            });
            expect(left, address).toBeLessThan(20);
        }
    }
});

test('the first stop of the Tab key leads past the menu', async ({ page, browserName }) => {
    // Safari on a Mac goes to a link with the Option key beside it.
    const tab = browserName === 'webkit' && process.platform === 'darwin' ? 'Alt+Tab' : 'Tab';
    await page.goto('/blog/how-to-feed-a-sourdough-starter');
    const skip = page.getByRole('link', { name: 'Skip to the text' });
    const isSeen = () => skip.evaluate((link) => getComputedStyle(link).clipPath === 'none');
    expect(await isSeen()).toBe(false);
    await page.keyboard.press(tab);
    await expect(skip).toBeFocused();
    expect(await isSeen()).toBe(true);
    await page.keyboard.press('Enter');
    await page.keyboard.press(tab);
    expect(await page.evaluate(() => document.activeElement?.closest('main') !== null)).toBe(true);
});

test.describe('without scripts', () => {
    test.use({ javaScriptEnabled: false });

    test('everything can be read, and the form can be sent', async ({ page }) => {
        await page.goto('/');
        await page.getByRole('link', { name: 'Older posts' }).click();
        await expect(page).toHaveURL('/?page=2');
        await page.getByRole('link', { name: 'Hello', exact: true }).click();
        await expect(page.getByRole('heading', { level: 1, name: 'Hello' })).toBeVisible();

        await page.goto('/contact');
        await page.getByRole('button', { name: 'Send' }).click();
        await expect(page.getByRole('alert')).toHaveText('Write a few words first.');
        await page.getByLabel('Your message').fill('Two loaves for Saturday, please.');
        await page.getByRole('button', { name: 'Send' }).click();
        await expect(page.getByRole('heading', { level: 1, name: 'Thank you' })).toBeVisible();
    });
});

test('what a package puts on every page works on a page that is kept', async ({ page }) => {
    await page.goto('/');
    const notice = page.getByRole('complementary', { name: 'Notice' });
    await expect(notice).toBeVisible();
    await page.getByRole('link', { name: 'Older posts' }).click();
    await expect(page).toHaveURL('/?page=2');
    await expect(notice).toBeVisible();
    await notice.getByRole('button', { name: 'I have read it' }).click();
    await expect(notice).toBeHidden();
    await page.goto('/about');
    await expect(page.getByRole('heading', { level: 1, name: 'About' })).toBeVisible();
    await expect(notice).toBeHidden();
});

test('the feed and the site map can be read by a program', async ({ page }) => {
    await page.goto('/');
    for (const address of ['/feed', '/sitemap.xml']) {
        const [entries, wrong] = await page.evaluate(async (address) => {
            const written = await (await fetch(address)).text();
            const read = new DOMParser().parseFromString(written, 'application/xml');

            return [read.querySelectorAll('item, url').length, read.querySelector('parsererror')?.textContent];
        }, address);
        expect(wrong, address).toBeUndefined();
        expect(entries, address).toBeGreaterThan(9);
    }
});
