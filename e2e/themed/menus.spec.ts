import { expect, test, type Locator, type Page, type Route } from '@playwright/test';
import { barriers, deleteMenus, signIn, visitor } from '../helpers';

/** Appearance → Menus, where the theme has one place for a menu. What there is to choose from is in `site/src/written.rs`. */

const SCREEN = '/admin/nav-menus';

const field = (within: Page | Locator, name: string) => within.getByRole('textbox', { name, exact: true });
const press = (within: Page | Locator, name: string) => within.getByRole('button', { name, exact: true }).click();
const notice = (page: Page) => page.locator('#wpbody-content .notice');
/** What is said beside the button that saves. */
const answer = (page: Page) => page.getByRole('alert');
/** What a screen reader is told of each move. */
const told = (page: Page) => page.locator('.menu-item-told');

const items = (page: Page) => page.getByRole('list', { name: 'Menu structure' }).getByRole('listitem');
const item = (page: Page, name: string) => items(page).filter({ has: page.locator('.menu-item-title', { hasText: new RegExp(`^${name}$`) }) });
/** The button of an item that opens it. */
const opens = (page: Page, name: string) => item(page, name).getByRole('button', { name: `Edit ${name} (` });

/** The menu as it is on the page: `About, -Team, --Ada`. */
const menuOn = (page: Page) =>
    items(page).evaluateAll((all) =>
        all
            .map((li) => '-'.repeat(Number(/depth-(\d)/.exec(li.className)?.[1])) + li.querySelector('.menu-item-title')?.textContent)
            .join(', '),
    );
const stands = (page: Page, menu: string) => expect.poll(() => menuOn(page)).toBe(menu);

/** One of the boxes with what can be added. */
const box = (page: Page, name: string) => page.locator('details').filter({ has: page.locator('summary', { hasText: new RegExp(`^${name}$`) }) });

/** Opens a box, and ticks and adds what it has of these names. */
async function add(page: Page, from: string, ...names: string[]) {
    const it = box(page, from);
    if ((await it.getAttribute('open')) === null) await it.locator('summary').click();
    for (const name of names) await it.getByRole('checkbox', { name, exact: true }).check();
    await press(it, 'Add to Menu');
}

/** Adds an address, or a heading where there is none. */
async function link(page: Page, text: string, address = '') {
    const it = box(page, 'Custom Links');
    if ((await it.getAttribute('open')) === null) await it.locator('summary').click();
    await field(it, 'URL').fill(address);
    await field(it, 'Link Text').fill(text);
    await press(it, 'Add to Menu');
}

/** Takes `name` by its handle and drags it past the middle of `target`, `right` pixels further right than it was. */
async function drag(page: Page, name: string, target: string, right = 0) {
    await item(page, name).scrollIntoViewIfNeeded();
    // Both at one moment: a page that is still on its way would be read twice otherwise.
    const { from, to } = await page.evaluate(
        ({ name, target }) => {
            const titles = [...document.querySelectorAll('#menu-to-edit .menu-item-title')];
            const handleOf = (one: string) => {
                const { left, top } = titles.find((title) => title.textContent === one)!.closest('.menu-item-handle')!.getBoundingClientRect();

                return { x: left + 100, y: top + 15 };
            };

            return { from: handleOf(name), to: handleOf(target) };
        },
        { name, target },
    );
    const past = to.y > from.y ? 20 : -20;
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + right, to.y + past, { steps: 12 });
}

async function open(page: Page, address = SCREEN) {
    await page.goto(address);
    await expect(field(page, 'Menu Name')).toBeVisible();
}

/** Saves the menu, and waits for the page that comes after that. */
async function save(page: Page, says: string, button = 'Save Menu') {
    await page.locator('.nav-menus').evaluate((before) => before.setAttribute('data-before', ''));
    await press(page, button);
    await expect(page.locator('.nav-menus:not([data-before])')).toBeVisible();
    await expect(notice(page)).toHaveText(says);
}

/** Makes a menu with these pages, and opens it. */
async function make(page: Page, name: string, ...pages: string[]) {
    await open(page, `${SCREEN}?menu=0`);
    await field(page, 'Menu Name').fill(name);
    for (const one of pages) await add(page, 'Pages', one);
    await save(page, `“${name}” has been created.`, 'Create Menu');
}

test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await signIn(page, 'admin@example.test');
});

test.afterEach(({ browser, baseURL }) => deleteMenus(browser, baseURL));

test('somebody puts a menu together with the mouse, and a visitor sees it at once', async ({ page, browser, baseURL }) => {
    const reader = await visitor(browser, baseURL);
    const top = reader.getByRole('navigation', { name: 'Menu' }).locator('a');
    await reader.goto('/');
    await expect(top).toHaveText(['About', 'Legal notice']);

    await page.goto('/admin');
    const admin = page.getByRole('navigation', { name: 'Main menu' });
    await admin.getByRole('link', { name: 'Appearance' }).click();
    await admin.getByRole('link', { name: 'Menus' }).click();
    await expect(page).toHaveURL(SCREEN);
    await expect(page.getByText('Create your first menu below.')).toBeVisible();

    await add(page, 'Pages', 'About', 'Team', 'Opening hours');
    await expect(box(page, 'Pages').getByRole('status')).toHaveText('3 items are at the bottom of the menu now.');
    // What is looked for is found by a part of its title.
    await box(page, 'Posts').locator('summary').click();
    await press(box(page, 'Posts'), 'Search');
    await box(page, 'Posts').getByRole('searchbox').fill('sOUR');
    await expect(box(page, 'Posts').getByRole('status')).toHaveText('1 result found.');
    await add(page, 'Posts', 'How to feed a sourdough starter');
    await press(box(page, 'Posts'), 'View All');
    await expect(box(page, 'Posts').getByRole('checkbox', { name: 'A book about bread' })).toBeVisible();
    await add(page, 'Categories', 'Recipes');
    await add(page, 'Home and Lists', 'Home');
    await link(page, 'Elsewhere', 'example.org/bread');
    await link(page, 'More');
    await stands(page, 'Team, Opening hours, About, How to feed a sourdough starter, Recipes, Home, Elsewhere, More');

    // Home to the front, and two pages under the one they belong to.
    await drag(page, 'Home', 'Team');
    await page.mouse.up();
    await drag(page, 'Team', 'About', 40);
    await page.mouse.up();
    await drag(page, 'Opening hours', 'Team', 35);
    await page.mouse.up();
    await stands(page, 'Home, About, -Team, -Opening hours, How to feed a sourdough starter, Recipes, Elsewhere, More');
    await expect(told(page)).toHaveText(/^Menu item moved/);

    await opens(page, 'How to feed a sourdough starter').click();
    await field(item(page, 'How to feed a sourdough starter'), 'Navigation Label').fill('Start here');
    await opens(page, 'Elsewhere').click();
    await item(page, 'Elsewhere').getByRole('checkbox', { name: 'Open link in a new tab' }).check();
    await field(page, 'Menu Name').fill('Main menu');
    await page.getByRole('checkbox', { name: 'Top of the page' }).check();
    await save(page, '“Main menu” has been created.', 'Create Menu');
    await expect(page).toHaveURL(/\/admin\/nav-menus\?menu=\d+$/);
    await stands(page, 'Home, About, -Team, -Opening hours, Start here, Recipes, Elsewhere, More');

    // The heading stands above nothing, so it isn't there yet.
    await reader.reload();
    await expect(top).toHaveText(['Home', 'About', 'Start here', 'Recipes', 'Elsewhere']);
    await expect(top.nth(0)).toHaveAttribute('aria-current', 'page');
    await expect(top.nth(4)).toHaveAttribute('href', 'https://example.org/bread');
    await top.nth(3).click();
    await expect(reader).toHaveURL('/category/recipes');

    // What an item is called follows what it leads to, and an item whose page is gone says so.
    await expect(box(page, 'Pages').getByRole('checkbox', { name: 'Legal notice' })).toBeVisible();
    await drag(page, 'Recipes', 'More', 40);
    await page.mouse.up();
    await stands(page, 'Home, About, -Team, -Opening hours, Start here, Elsewhere, More, -Recipes');
    await save(page, '“Main menu” has been updated.');
    await reader.reload();
    await expect(top).toHaveText(['Home', 'About', 'Start here', 'Elsewhere', 'More']);
    expect(await top.nth(4).getAttribute('href')).toBeNull();
    await reader.context().close();
});

test('an item is moved, set and taken out with the keyboard alone', async ({ page }) => {
    await make(page, 'Keys', 'About', 'Team', 'Opening hours', 'Legal notice');
    const key = async (name: string, pressed: string, then: string, says: string) => {
        await opens(page, name).press(pressed);
        await stands(page, then);
        await expect(opens(page, name)).toBeFocused();
        await expect(told(page)).toHaveText(says);
    };
    await key('Team', 'ArrowRight', 'About, -Team, Opening hours, Legal notice', 'Menu item is now a sub-item');
    await expect(opens(page, 'Team')).toHaveAccessibleName('Edit Team (Page, sub-item 1 of 1 under About)');
    await key('Opening hours', 'ArrowUp', 'About, -Opening hours, -Team, Legal notice', 'Menu item moved up');
    await key('Opening hours', 'ArrowDown', 'About, -Team, -Opening hours, Legal notice', 'Menu item moved down');
    await key('About', 'ArrowDown', 'Legal notice, About, -Team, -Opening hours', 'Menu item moved down');
    await key('Team', 'ArrowLeft', 'Legal notice, About, -Opening hours, Team', 'Menu item moved out of submenu');
    // Where there is no way, nothing happens.
    await opens(page, 'Legal notice').press('ArrowLeft');
    await opens(page, 'Legal notice').press('ArrowUp');
    await stands(page, 'Legal notice, About, -Opening hours, Team');

    await opens(page, 'Team').press('Enter');
    await expect(opens(page, 'Team')).toHaveAttribute('aria-expanded', 'true');
    const team = item(page, 'Team');
    await team.getByRole('button', { name: 'Under About' }).press('Enter');
    await stands(page, 'Legal notice, About, -Opening hours, -Team');
    await team.getByRole('button', { name: 'Under Opening hours' }).press('Enter');
    await stands(page, 'Legal notice, About, -Opening hours, --Team');
    // The way that was taken is closed now, and another one has the focus.
    await expect(team.getByRole('button', { name: 'Up one' })).toBeFocused();
    await team.getByRole('button', { name: 'Out from under Opening hours' }).press('Enter');
    await team.getByRole('button', { name: 'To the top' }).press('Enter');
    await stands(page, 'Team, Legal notice, About, -Opening hours');
    await team.getByRole('combobox', { name: 'Menu Order' }).selectOption('3 of 3');
    await stands(page, 'Legal notice, About, -Opening hours, Team');
    await expect(team.getByRole('combobox', { name: 'Menu Order' })).toBeFocused();
    await team.getByRole('combobox', { name: 'Menu Parent' }).selectOption('Legal notice');
    await stands(page, 'Legal notice, -Team, About, -Opening hours');
    await expect(told(page)).toHaveText('Menu parent updated');

    // What was below the one that goes takes its place, and the focus goes on.
    await opens(page, 'About').press('Enter');
    await item(page, 'About').getByRole('button', { name: 'Remove' }).press('Enter');
    await stands(page, 'Legal notice, -Team, Opening hours');
    await expect(opens(page, 'Opening hours')).toBeFocused();
    await expect(told(page)).toHaveText('Menu item removed');

    await field(page, 'Menu Name').press('Enter');
    await expect(notice(page)).toHaveText('“Keys” has been updated.');
    await stands(page, 'Legal notice, -Team, Opening hours');
});

test('a drag that is broken off leaves everything as it was', async ({ page }) => {
    await make(page, 'Broken off', 'About', 'Team', 'Legal notice');
    await drag(page, 'About', 'Legal notice');
    await expect(page.locator('.menu-moving')).toBeVisible();
    await page.keyboard.press('Escape');
    await page.mouse.up();
    await expect(page.locator('.menu-moving, .sortable-placeholder')).toHaveCount(0);
    await stands(page, 'About, Team, Legal notice');
    // A click on an item is no drag, and opens nothing.
    await item(page, 'Team').locator('.menu-item-title').click();
    await expect(opens(page, 'Team')).toHaveAttribute('aria-expanded', 'false');
    // With nothing changed, one may go.
    page.on('dialog', (dialog) => {
        throw new Error(`asked: ${dialog.message()}`);
    });
    await page.getByRole('link', { name: 'Manage Locations' }).click();
    await expect(page.getByRole('heading', { name: 'Menus', level: 1 })).toBeVisible();
    await expect(page).toHaveURL(`${SCREEN}/locations`);
});

test('a long menu scrolls while an item is dragged to its end', async ({ page }) => {
    await open(page);
    await field(page, 'Menu Name').fill('Long');
    for (let at = 0; at < 40; at += 1) await link(page, `Place ${at}`, `/place/${at}`);
    await page.evaluate(() => scrollTo(0, 0));
    const box = (await item(page, 'Place 0').locator('.menu-item-handle').boundingBox())!;
    await page.mouse.move(box.x + 100, box.y + 15);
    await page.mouse.down();
    await page.mouse.move(box.x + 100, 800, { steps: 5 });
    await page.mouse.move(box.x + 100, 890, { steps: 5 });
    await expect.poll(() => page.evaluate(() => Math.round(scrollY + innerHeight - document.documentElement.scrollHeight))).toBeGreaterThan(-2);
    const last = (await item(page, 'Place 39').locator('.menu-item-handle').boundingBox())!;
    await page.mouse.move(box.x + 100, last.y + 40, { steps: 5 });
    await page.mouse.up();
    const names = (await menuOn(page)).split(', ');
    expect([names.length, names[0], names.at(-1)]).toEqual([40, 'Place 1', 'Place 0']);

    // Where the page ends, a drag begins without moving it.
    const scrolled = () => page.evaluate(() => scrollY);
    await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
    const end = await scrolled();
    await drag(page, 'Place 0', 'Place 39');
    expect(await scrolled()).toBe(end);
    await page.mouse.up();
    expect((await menuOn(page)).split(', ').slice(-2)).toEqual(['Place 0', 'Place 39']);
});

test('what is not saved is not lost without a question', async ({ page }) => {
    await make(page, 'Unsaved', 'About', 'Team');
    const asked: string[] = [];
    let goes = false;
    page.on('dialog', async (dialog) => {
        asked.push(dialog.type());
        await (goes ? dialog.accept() : dialog.dismiss());
    });
    await opens(page, 'Team').press('ArrowUp');
    await page.getByRole('link', { name: 'create a new menu' }).click();
    await expect.poll(() => asked.length).toBe(1);
    await stands(page, 'Team, About');
    // As it was before, there is nothing to lose.
    await opens(page, 'Team').press('ArrowDown');
    await page.getByRole('link', { name: 'create a new menu' }).click();
    await expect(page.getByRole('button', { name: 'Create Menu' })).toBeVisible();
    expect(asked).toEqual(['confirm']);

    await field(page, 'Menu Name').fill('Never saved');
    await page.getByRole('button', { name: 'Select', exact: true }).click();
    await expect.poll(() => asked.length).toBe(2);
    await expect(field(page, 'Menu Name')).toHaveValue('Never saved');
    goes = true;
    await page.getByRole('navigation', { name: 'Main menu' }).getByRole('link', { name: 'Posts', exact: true }).click();
    await expect(page.getByRole('heading', { name: 'Posts', level: 1 })).toBeVisible();
    expect(asked).toHaveLength(3);
});

test('two people at one menu are told of each other, and nobody loses what they did', async ({ page, browser, baseURL }) => {
    await make(page, 'Shared', 'About', 'Team');
    const other = await visitor(browser, baseURL);
    await signIn(other, 'admin@example.test');
    await open(other);
    await opens(other, 'Team').press('ArrowRight');
    await save(other, '“Shared” has been updated.');

    await add(page, 'Pages', 'Legal notice');
    await press(page, 'Save Menu');
    await expect(answer(page)).toContainText("Somebody else saved this menu after you opened it, so yours isn't saved yet.");
    await stands(page, 'About, Team, Legal notice');
    const [now] = await Promise.all([page.waitForEvent('popup'), page.getByRole('link', { name: 'See the menu as it is now' }).click()]);
    await expect(opens(now, 'Team')).toBeVisible();
    await stands(now, 'About, -Team');
    await now.close();
    await save(page, '“Shared” has been updated.', 'Save mine in its place');
    await stands(page, 'About, Team, Legal notice');

    // The place was free when this page was opened, and somebody has given it to another menu since.
    await make(other, 'Another', 'About');
    await other.getByRole('checkbox', { name: 'Top of the page' }).check();
    await save(other, '“Another” has been updated.');
    await page.getByRole('checkbox', { name: 'Top of the page' }).check();
    await press(page, 'Save Menu');
    await expect(answer(page)).toContainText('“Top of the page” shows “Another” now, which somebody else chose after you opened this page.');
    await save(page, '“Shared” has been updated.', 'Show this menu there');
    await open(other);
    await expect(other.getByText('(Currently set to: Shared)')).toBeVisible();

    // And it is deleted while somebody still works on it.
    other.on('dialog', (dialog) => dialog.accept());
    await other.getByLabel('Select a menu to edit:').selectOption({ label: 'Shared (Top of the page)' });
    await press(other, 'Select');
    await expect(field(other, 'Menu Name')).toHaveValue('Shared');
    await press(other, 'Delete Menu');
    await expect(notice(other)).toHaveText('“Shared” has been deleted.');
    await opens(page, 'Team').press('ArrowRight');
    await press(page, 'Save Menu');
    await expect(answer(page)).toContainText("Somebody else deleted this menu after you opened it, so yours isn't saved yet.");
    await save(page, '“Shared” has been created.', 'Save it as a new menu');
    await stands(page, 'About, -Team, Legal notice');
    await other.context().close();
});

test('whoever is signed out meanwhile signs in again and saves what they did', async ({ page }) => {
    await make(page, 'Signed out', 'About', 'Team');
    await opens(page, 'Team').press('ArrowRight');
    await page.context().clearCookies();
    await press(page, 'Save Menu');
    await expect(answer(page)).toContainText('You are signed out, so nothing was saved.');
    const [again] = await Promise.all([page.waitForEvent('popup'), answer(page).getByRole('link', { name: 'Sign in' }).click()]);
    await signIn(again, 'admin@example.test');
    await again.close();
    await save(page, '“Signed out” has been updated.');
    await stands(page, 'About, -Team');
});

test('what was not saved says why, stays as it is, and can be sent again', async ({ page }) => {
    await make(page, 'Answers', 'About', 'Team');
    await opens(page, 'Team').press('ArrowRight');
    const gaveUp = 'This took too long and was given up. Nothing was changed: send it again.';
    const json = (status: number, said: object, headers = {}) => (route: Route) => route.fulfill({ status, json: said, headers });
    for (const [answers, says] of [
        [(route: Route) => route.abort(), "The site didn't answer. Look at your connection and try again."],
        [(route: Route) => route.fulfill({ status: 502, body: '<h1>Bad gateway</h1>' }), 'Something went wrong, so nothing was saved. Try again.'],
        [json(504, { message: gaveUp, nothing_changed: true }), gaveUp],
        [json(409, { message: 'Nothing was changed.', nothing_changed: true }), 'Nothing was changed.'],
        [json(403, { message: 'Forbidden' }), 'You may not change the menus any more, so nothing was saved.'],
        [json(401, { message: 'A code first' }, { 'x-admin-asks': 'code' }), 'A code is needed first, so nothing was saved.'],
    ] as const) {
        await page.route((url) => url.pathname === '/admin/nav-menus', answers, { times: 1 });
        await press(page, 'Save Menu');
        await expect(answer(page)).toContainText(says);
        await expect(page.getByRole('button', { name: 'Save Menu' })).toBeEnabled();
        await stands(page, 'About, -Team');
    }
    await expect(answer(page).getByRole('link', { name: 'Type the code' })).toBeVisible();
    await save(page, '“Answers” has been updated.');
    await stands(page, 'About, -Team');
});

test('what is wrong is said at its field, and the first of them has the focus', async ({ page }) => {
    await make(page, 'Taken');
    await open(page, `${SCREEN}?menu=0`);
    await link(page, 'Good', '/good');
    await link(page, 'Bad', 'javascript:alert(1)');
    await field(page, 'Menu Name').fill('taken');
    await press(page, 'Create Menu');
    await expect(answer(page)).toContainText("The menu isn't saved yet.");
    const address = field(item(page, 'Bad'), 'URL');
    await expect(address).toBeFocused();
    await expect(address).toHaveAccessibleDescription(/^An address begins with https:\/\//);
    await expect(address).toHaveAttribute('aria-invalid', 'true');
    await address.fill('/better');
    await expect(address).not.toHaveAttribute('aria-invalid');
    await press(page, 'Create Menu');
    await expect(field(page, 'Menu Name')).toBeFocused();
    await expect(field(page, 'Menu Name')).toHaveAccessibleDescription('Another menu has this name. Give this one another.');
    await field(page, 'Menu Name').fill('Better');
    await save(page, '“Better” has been created.', 'Create Menu');
});

test('on a phone everything can be reached, and an item is taken by its points', async ({ page, browserName, browser, baseURL }) => {
    await make(page, 'In the hand', 'About', 'Team', 'Legal notice');
    const phone = await browser.newContext({ baseURL, viewport: { width: 360, height: 740 }, hasTouch: true });
    const hand = await phone.newPage();
    await signIn(hand, 'admin@example.test');
    await open(hand);
    const wider = () => hand.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    expect(await wider()).toBeLessThanOrEqual(0);
    await opens(hand, 'Team').tap();
    await item(hand, 'Team').getByRole('button', { name: 'Under About' }).tap();
    await stands(hand, 'About, -Team, Legal notice');
    expect(await wider()).toBeLessThanOrEqual(0);
    expect(await barriers(hand)).toEqual([]);
    await opens(hand, 'Team').tap();

    // Only Chromium takes a finger that moves from a test.
    if (browserName === 'chromium') {
        const finger = await phone.newCDPSession(hand);
        const touch = (type: string, ...touchPoints: { x: number; y: number }[]) => finger.send('Input.dispatchTouchEvent', { type, touchPoints } as never);
        const [grip, about] = [
            (await item(hand, 'Legal notice').locator('.menu-item-grip').boundingBox())!,
            (await item(hand, 'About').locator('.menu-item-handle').boundingBox())!,
        ];
        const [x, y] = [grip.x + grip.width / 2, grip.y + grip.height / 2];
        await touch('touchStart', { x, y });
        for (let step = 1; step <= 10; step += 1) await touch('touchMove', { x, y: y + ((about.y + 10 - y) * step) / 10 });
        await touch('touchEnd');
        await stands(hand, 'Legal notice, About, -Team');
    }
    await save(hand, '“In the hand” has been updated.');
    await phone.close();
});

test('everybody can use the screen', async ({ page }) => {
    await make(page, 'For everybody', 'About', 'Team');
    await opens(page, 'Team').press('ArrowRight');
    await opens(page, 'Team').press('Enter');
    await link(page, 'Bad', 'javascript:alert(1)');
    await press(page, 'Save Menu');
    await expect(answer(page)).toBeVisible();
    expect(await barriers(page)).toEqual([]);
    for (const name of ['Posts', 'Categories']) {
        await box(page, name).locator('summary').click();
        await expect(box(page, name).getByRole('checkbox').first()).toBeVisible();
        expect(await barriers(page), name).toEqual([]);
    }
    page.on('dialog', (dialog) => dialog.accept());
    await page.getByRole('link', { name: 'Manage Locations' }).click();
    await expect(page.getByText('This site has one place for a menu.')).toBeVisible();
    expect(await barriers(page)).toEqual([]);
});
