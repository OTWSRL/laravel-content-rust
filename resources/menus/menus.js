// Appearance → Menus: somebody puts a menu together here, and saves it as a whole.
//
// A menu is a list of items in the order one reads them, each on a level: how many stand above it. The server keeps it the same
// way. Whatever is done here changes that list, and the page is drawn from it.

const within = (number, least, most) => Math.max(least, Math.min(number, most));

/**
 * The list, and where its items can go. A step is where an item goes with all below it: in front of which place of the list
 * without them, and on which level. No step gives an item that stays another one to stand under.
 */
export class Menu {
    constructor(items, mostLevels = 5) {
        this.items = items;
        this.mostLevels = mostLevels;
    }

    /** Where what stands below the item at `at` ends: the place behind the last of them. */
    end(at) {
        let end = at + 1;
        while (end < this.items.length && this.items[end].level > this.items[at].level) end += 1;

        return end;
    }

    /** The place of the item that the one at `at` stands under, or -1. */
    parent(at) {
        let above = at - 1;
        while (above >= 0 && this.items[above].level >= this.items[at].level) above -= 1;

        return above;
    }

    /** The places of those that stand side by side with the one at `at`, its own among them. */
    siblings(at) {
        const parent = this.parent(at);
        const end = parent < 0 ? this.items.length : this.end(parent);
        const all = [];
        for (let one = parent + 1; one < end; one = this.end(one)) all.push(one);

        return all;
    }

    /** The deepest level on which the item at `at` can stand with all below it. */
    deepest(at) {
        const levels = this.items.slice(at, this.end(at)).map(({ level }) => level);

        return this.mostLevels - 1 - (Math.max(...levels) - levels[0]);
    }

    /** The step of each way that is open to the item at `at`, as WordPress's links go. */
    ways(at) {
        const { items } = this;
        const { level } = items[at];
        const [length, deepest, parent] = [this.end(at) - at, this.deepest(at), this.parent(at)];
        const ways = {};
        for (let to = at - 1; to >= 0 && !ways.up; to -= 1) {
            const beside = to && (items[to].level || Math.min(level, items[to - 1].level + 1));
            if (beside <= deepest) ways.up = { to, level: beside };
        }
        for (let next = at + length; next < items.length && !ways.down; next += 1) {
            const beside = within(level, items[next + 1]?.level ?? 0, items[next].level + 1);
            if (beside <= deepest) ways.down = { to: next + 1 - length, level: beside };
        }
        if (at - 1 > parent && level < deepest) ways.right = { to: at, level: level + 1 };
        if (parent >= 0) ways.left = { to: this.end(parent) - length, level: level - 1 };
        if (at > 0) ways.top = { to: 0, level: 0 };

        return ways;
    }

    /** The places of those that the one at `at` can stand under. */
    parents(at) {
        const [end, deepest] = [this.end(at), this.deepest(at)];

        return [...this.items.keys()].filter((one) => (one < at || one >= end) && this.items[one].level < deepest);
    }

    /** Under the item at `parent`, or at the top with -1: behind all that are there. */
    under(at, parent) {
        const end = parent < 0 ? this.items.length : this.end(parent);

        return { to: this.without(at, end), level: parent < 0 ? 0 : this.items[parent].level + 1 };
    }

    /** At the place `place` among those it stands side by side with, counted from 0. */
    among(at, place) {
        const others = this.siblings(at).filter((one) => one !== at);
        const to = others[place] ?? (others.length ? this.end(others.at(-1)) : at);

        return { to: this.without(at, to), level: this.items[at].level };
    }

    /** What the place `to` is in the list without the item at `at` and those below it. */
    without(at, to) {
        return to > at ? to - (this.end(at) - at) : to;
    }

    /** In front of the place `to` of that list, as near to `level` as it can be there. */
    near(at, to, level) {
        const others = this.items.toSpliced(at, this.end(at) - at);
        const least = others[to]?.level ?? 0;
        const most = Math.min(to ? others[to - 1].level + 1 : 0, this.deepest(at));

        return least <= most ? { to, level: within(level, least, most) } : undefined;
    }

    /** Moves the item at `at` with all below it. */
    go(at, { to, level }) {
        const block = this.items.splice(at, this.end(at) - at);
        const by = level - block[0].level;
        for (const item of block) item.level += by;
        this.items.splice(to, 0, ...block);
    }

    /** Takes the item at `at` out. What stands below it takes its place. */
    remove(at) {
        for (let below = this.end(at) - 1; below > at; below -= 1) this.items[below].level -= 1;
        this.items.splice(at, 1);
    }
}

/** An element, what it is, and what is in it: elements and texts. A text stays one, whoever has typed it. */
function make(tag, { dataset = {}, ...is } = {}, ...inside) {
    const element = document.createElement(tag);
    Object.assign(element.dataset, dataset);
    for (const [name, value] of Object.entries(is)) {
        if (name in element) element[name] = value;
        else element.setAttribute(name, value);
    }
    element.append(...inside.filter(Boolean));

    return element;
}

const button = (textContent, does, more) => {
    const element = make('button', { type: 'button', className: 'button', textContent, ...more });
    element.addEventListener('click', does);

    return element;
};

/** Asks the site for something, or sends it `body`. An answer that never came has the status 0. */
async function ask(address, { body, signal } = {}) {
    const headers = { Accept: 'application/json' };
    const token = /(?:^|; )XSRF-TOKEN=([^;]*)/.exec(document.cookie)?.[1] ?? '';
    const sends = body && {
        method: 'POST',
        headers: { ...headers, 'Content-Type': 'application/json', 'X-XSRF-TOKEN': decodeURIComponent(token) },
        body: JSON.stringify(body),
    };
    try {
        const answer = await fetch(address, { headers, signal, ...sends });
        const { ok, status } = answer;
        const isOut = status === 401 || answer.headers.has('x-csrf-error');

        return { ok, status, first: isOut && (answer.headers.get('x-admin-asks') ?? 'sign-in'), said: await answer.json().catch(() => ({})) };
    } catch {
        return { ok: false, status: 0, said: {} };
    }
}

/** What is said of an answer that isn't the one that was hoped for. */
function why({ status, first, said }, so = 'nothing was saved') {
    const again = 'then press the button here once more.';
    if (first === 'code') return `A code is needed first, so ${so}. Type it in another tab, ${again}`;
    if (first) return `You are signed out, so ${so}. Sign in again in another tab, ${again}`;
    // The admin's own words for a change that was given up.
    if ('nothing_changed' in said) return said.message;
    if (status === 403) return `You may not change the menus any more, so ${so}.`;

    return status ? `Something went wrong, so ${so}. Try again.` : `The site didn't answer. Look at your connection and try again.`;
}

/** Goes to a page of the admin by a link, as everything there does: where something is unsaved, the admin asks first. */
function visit(root, address) {
    // Whoever has gone elsewhere meanwhile isn't called back.
    if (!root.isConnected) return;
    const link = make('a', { href: address, hidden: true });
    root.append(link);
    link.click();
    link.remove();
}

/** What an item is called here. One whose title isn't shown to whoever looks goes by what it is. */
const called = (item) => item.words || item.title || item.sort;

const isHeading = (item) => item.leads_to === 'link' && !item.address;

const HINT =
    'Drag the items into the order you prefer. Click the arrow on the right of the item to reveal additional configuration options. ' +
    'While that arrow has the focus, the arrow keys move the item.';

/** The ways an item can go: what each is called, and what is said once it went. */
const WAYS = [
    ['up', () => 'Up one', 'Menu item moved up'],
    ['down', () => 'Down one', 'Menu item moved down'],
    ['right', (beside) => `Under ${beside}`, 'Menu item is now a sub-item'],
    ['left', (_, above) => `Out from under ${above}`, 'Menu item moved out of submenu'],
    ['top', () => 'To the top', 'Menu item moved to the top'],
];

const KEYS = { ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right' };
const MIRRORED = { ...KEYS, ArrowLeft: 'right', ArrowRight: 'left' };

/** The menu on the page: the list, and what can be set for each item. */
class Structure {
    constructor(root, { menu, items, most_items, most_levels }, changed) {
        this.menu = new Menu(items, most_levels);
        this.most = most_items;
        this.changed = changed;
        this.empty = menu
            ? 'Add menu items from the boxes under “Add menu items”.'
            : 'Give your menu a name and add items to it from the boxes under “Add menu items”. Then click Create Menu.';
        this.name = root.querySelector('#menu-name');
        this.list = root.querySelector('#menu-to-edit');
        this.told = root.querySelector('.menu-item-told');
        this.hint = root.querySelector('#menu-instructions');
        /** The elements of each item. They go where it goes. */
        this.rows = new Map();
        this.list.addEventListener('pointerdown', (event) => this.takes(event));
        this.draw();
    }

    get isRightToLeft() {
        return getComputedStyle(this.list).direction === 'rtl';
    }

    at(item) {
        return this.menu.items.indexOf(item);
    }

    /** Says it to whoever listens. The same words are said again. */
    tell(text) {
        this.told.textContent = this.told.textContent === text ? `${text}\u{a0}` : text;
    }

    /** Draws the list as it is now: with all that is open, or while somebody types for one item, with what is open of that one. */
    draw(typed) {
        const { items } = this.menu;
        this.hint.textContent = items.length ? HINT : this.empty;
        for (const [item, row] of this.rows) {
            if (items.includes(item)) continue;
            row.li.remove();
            this.rows.delete(item);
        }
        items.forEach((item, at) => {
            if (!this.rows.has(item)) this.rows.set(item, this.row(item));
            const row = this.rows.get(item);
            if (this.list.children[at] !== row.li) this.list.insertBefore(row.li, this.list.children[at] ?? null);
            this.label(item, at, row);
            if (row.panel && (!typed || typed === item)) this.place(item, at, row.panel);
        });
    }

    /** One item of the list, closed. */
    row(item) {
        const row = {
            title: make('span', { className: 'menu-item-title', dir: 'auto' }),
            sub: make('span', { className: 'is-submenu', textContent: 'sub item' }),
            state: make('span', { className: 'item-state' }),
            sort: make('span', { className: 'item-type' }),
            edit: button('', () => this.open(item, !row.panel), { className: 'item-edit', 'aria-expanded': 'false' }),
        };
        const handle = make(
            'div',
            { className: 'menu-item-handle' },
            make('span', { className: 'menu-item-grip', 'aria-hidden': 'true' }),
            make('span', { className: 'item-title' }, row.title, ' ', row.sub),
            row.state,
            row.sort,
            row.edit,
        );
        row.li = make('li', {}, handle);
        row.edit.addEventListener('keydown', (event) => {
            const way = (this.isRightToLeft ? MIRRORED : KEYS)[event.key];
            if (!way || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
            event.preventDefault();
            if (this.moves(item, way)) row.edit.focus();
        });

        return row;
    }

    /** Says what the item at `at` is called, what it is, and where it stands. */
    label(item, at, { li, title, sub, state, sort, edit, panel }) {
        const [siblings, parent] = [this.menu.siblings(at), this.menu.parent(at)];
        const place = `${siblings.indexOf(at) + 1} of ${siblings.length}`;
        const where = parent < 0 ? place : `sub-item ${place} under ${called(this.menu.items[parent])}`;
        li.className = `menu-item menu-item-depth-${item.level}${panel ? ' menu-item-edit-active' : ''}${item.state ? ' is-hidden' : ''}`;
        if (isHeading(item)) item.sort = 'Heading';
        else if (item.leads_to === 'link') item.sort = 'Custom Link';
        [title.textContent, sort.textContent, state.textContent] = [called(item), item.sort, item.state ?? ''];
        [sub.hidden, state.hidden] = [item.level === 0, !item.state];
        edit.setAttribute('aria-label', `Edit ${called(item)} (${[item.sort, item.state, where].filter(Boolean).join(', ')})`);
    }

    /** Opens what can be set for an item, or closes it. */
    open(item, opens = true) {
        const row = this.rows.get(item);
        row.edit.setAttribute('aria-expanded', opens);
        row.panel?.element.remove();
        row.panel = opens ? this.panel(item) : undefined;
        if (row.panel) {
            row.li.append(row.panel.element);
            this.place(item, this.at(item), row.panel);
        }
        this.label(item, this.at(item), row);

        return row.panel;
    }

    /** What can be set for an item. */
    panel(item) {
        const fields = {};
        const field = (name, label, value, typed) => {
            const wrong = make('span', { className: 'field-error', hidden: true, id: `menu-item-wrong-${(this.count = (this.count ?? 0) + 1)}` });
            const input = make('input', { type: 'text', value, autocomplete: 'off', dir: 'auto', 'aria-describedby': wrong.id });
            input.addEventListener('input', () => {
                typed(input.value.trim());
                wrong.hidden = true;
                input.removeAttribute('aria-invalid');
                this.draw(item);
                this.changed();
            });
            // What else is open names this item too.
            input.addEventListener('change', () => this.draw());
            fields[name] = { input, wrong };

            return make('p', {}, make('label', {}, make('span', {}, label), input), wrong);
        };
        const newTab = make('input', { type: 'checkbox', checked: item.new_tab });
        newTab.addEventListener('change', () => {
            item.new_tab = newTab.checked;
            this.changed();
        });
        const select = (step, said) => {
            const element = make('select');
            element.addEventListener('change', () => {
                this.goes(item, step(this.at(item), Number(element.value)), said);
                element.focus();
            });

            return element;
        };
        const parent = select((at, to) => this.menu.under(at, to), 'Menu parent updated');
        const order = select((at, to) => this.menu.among(at, to), 'Menu order updated');
        const moves = make('span', { className: 'menu-item-moves' });
        const note = make('p', { className: 'menu-item-note' });
        const original = item.title && (item.url ? make('a', { href: item.url, target: '_blank', rel: 'noopener' }, item.title) : item.title);
        const element = make(
            'div',
            { className: 'menu-item-settings' },
            note,
            item.leads_to === 'link' &&
                field('address', 'URL', item.address ?? '', (typed) => {
                    // What was wrong with the address that was there isn't said of another one.
                    [item.address, item.url, item.state, item.why] = [typed, undefined, undefined, undefined];
                }),
            field('words', 'Navigation Label', item.words ?? item.title ?? '', (typed) => {
                // The title of what it leads to isn't the menu's: where it changes, it changes here.
                item.words = typed && typed !== item.title ? typed : undefined;
            }),
            make('p', {}, make('label', {}, newTab, ' Open link in a new tab')),
            make(
                'p',
                { className: 'field-parent-order' },
                make('label', {}, make('span', {}, 'Menu Parent'), parent),
                make('label', {}, make('span', {}, 'Menu Order'), order),
            ),
            make('p', { className: 'field-move' }, make('span', {}, 'Move'), moves),
            original && make('p', { className: 'link-to-original' }, 'Original: ', original),
            make('p', { className: 'menu-item-actions' }, button('Remove', () => this.remove(item), { className: 'button-link button-link-delete item-delete' })),
        );
        fields.words.input.placeholder = item.title ?? '';

        return { element, fields, parent, order, moves, note, newTab };
    }

    /** What the open item at `at` says of its place, and the ways it can go from there. */
    place(item, at, { parent, order, moves, note, newTab }) {
        const { menu } = this;
        const { items } = menu;
        const [above, siblings, ways] = [menu.parent(at), menu.siblings(at), menu.ways(at)];
        const option = (value, text, selected) => make('option', { value, textContent: text, selected });
        parent.replaceChildren(
            option(-1, 'No Parent', above < 0),
            ...menu.parents(at).map((one) => option(one, `${'— '.repeat(items[one].level)}${called(items[one])}`, one === above)),
        );
        order.replaceChildren(...siblings.map((one, place) => option(place, `${place + 1} of ${siblings.length}`, one === at)));
        const names = [siblings[siblings.indexOf(at) - 1], above].map((one) => items[one] && called(items[one]));
        moves.replaceChildren(
            ...WAYS.filter(([way]) => ways[way]).map(([way, label]) =>
                button(
                    label(...names),
                    () => {
                        this.moves(item, way);
                        // The way that was taken may be closed now.
                        (moves.querySelector(`[data-way="${way}"]`) ?? moves.querySelector('button') ?? this.rows.get(item).edit).focus();
                    },
                    { className: 'button-link', dataset: { way } },
                ),
            ),
        );
        newTab.closest('p').hidden = isHeading(item);
        note.textContent = this.note(item, menu.end(at) > at + 1);
        note.hidden = !note.textContent;
    }

    /** What is to be known of an item that visitors don't see, or not always. */
    note(item, hasSome) {
        if (isHeading(item)) return 'This is a heading. Visitors see it while something below it is on the site.';
        if (!item.state) return '';
        const isGone = item.leads_to === 'unknown' || item.state === 'Deleted';

        return [
            `Visitors don't see this item, because ${item.why}.`,
            hasSome && 'They see what is below it in its place.',
            isGone && 'It goes when you save the menu.',
        ]
            .filter(Boolean)
            .join(' ');
    }

    goes(item, step, said) {
        this.menu.go(this.at(item), step);
        this.draw();
        this.changed();
        this.tell(said);
    }

    /** Moves an item one way, if that is open. Says whether it was. */
    moves(item, way) {
        const step = this.menu.ways(this.at(item))[way];
        if (step) this.goes(item, step, WAYS.find(([name]) => name === way)[2]);

        return Boolean(step);
    }

    remove(item) {
        const at = this.at(item);
        this.menu.remove(at);
        this.draw();
        this.changed();
        this.tell('Menu item removed');
        const next = this.menu.items[at] ?? this.menu.items[at - 1];
        (next ? this.rows.get(next).edit : this.name).focus();
    }

    /** Adds what was chosen at the bottom, as far as there is room, and says how many that were. */
    add(chosen) {
        const added = chosen.slice(0, this.most - this.menu.items.length).map((one) => ({ ...one, new_tab: false, level: 0 }));
        this.menu.items.push(...added);
        this.draw();
        this.changed();

        return added.length;
    }

    /** An item is taken by its handle: with the mouse anywhere, with a finger at the grip, since the rest scrolls the page. */
    takes(event) {
        const handle = event.target.closest('.menu-item-handle');
        const isTaken = event.pointerType === 'mouse' ? !event.target.closest('button') : event.target.closest('.menu-item-grip');
        if (!handle || !isTaken || event.button || !event.isPrimary) return;
        event.preventDefault();
        const [item] = [...this.rows].find(([, { li }]) => li.contains(handle));
        this.drops = drag(this, item, event);
    }
}

/** How far the pointer goes before an item goes with it, in pixels: less is a click. */
const BEGINS = 3;
/** How near to an edge of the window the page scrolls, in pixels. */
const EDGE = 60;

/** Has `item` follow the pointer, and puts it where it is let go. Returns what takes it back. */
function drag(structure, item, { clientX, clientY, pointerId }) {
    const { menu, list } = structure;
    const at = structure.at(item);
    const block = menu.items.slice(at, menu.end(at)).map((one) => structure.rows.get(one).li);
    const others = [...list.children].filter((li) => !block.includes(li));
    const level = parseFloat(getComputedStyle(list).getPropertyValue('--menu-level')) * (structure.isRightToLeft ? -1 : 1);
    const over = new AbortController();
    const hole = make('li', { className: 'sortable-placeholder' });
    let [x, y] = [clientX, clientY];
    let ghost, step, scrolls;

    const begins = () => {
        const box = list.getBoundingClientRect();
        ghost = make('ul', { className: 'menu menu-moving', 'aria-hidden': 'true' }, ...block.map((li) => li.cloneNode(true)));
        for (const open of ghost.querySelectorAll('.menu-item-settings')) open.remove();
        Object.assign(ghost.style, { top: `${block[0].getBoundingClientRect().top}px`, left: `${box.left}px`, width: `${box.width}px` });
        list.after(ghost);
        hole.style.height = `${ghost.offsetHeight}px`;
        // First this and then those: a page that is shorter in between would be scrolled back where it was at its end.
        block[0].before(hole);
        for (const li of block) li.hidden = true;
        list.classList.add('is-sorting');
        scrolls = setInterval(() => {
            const by = Math.min(0, y - EDGE) || Math.max(0, y - innerHeight + EDGE);
            if (!by) return;
            scrollBy(0, within(by, -EDGE, EDGE) / 3);
            follows();
        }, 16);
    };
    const follows = () => {
        ghost.style.transform = `translate(${x - clientX}px, ${y - clientY}px)`;
        const middle = (li) => li.getBoundingClientRect().top + li.firstChild.offsetHeight / 2;
        const line = middle(ghost.firstChild);
        const to = others.filter((li) => middle(li) < line).length;
        // Where it can't stand, the place before is still the one.
        step = menu.near(at, to, item.level + Math.round((x - clientX) / level)) ?? step;
        if (!step) return;
        hole.className = `sortable-placeholder menu-item-depth-${step.level}`;
        const next = others[step.to] ?? null;
        if (!hole.isConnected || hole.nextSibling !== next) list.insertBefore(hole, next);
    };
    const ends = (isPut) => {
        over.abort();
        clearInterval(scrolls);
        ghost?.remove();
        hole.remove();
        for (const li of block) li.hidden = false;
        list.classList.remove('is-sorting');
        if (isPut && step) structure.goes(item, step, 'Menu item moved');
    };
    const on = (name, does) => addEventListener(name, does, { signal: over.signal, capture: true });
    const goes = (event) => {
        [x, y] = [event.clientX, event.clientY];
        if (!ghost && Math.hypot(x - clientX, y - clientY) < BEGINS) return;
        if (!ghost) begins();
        follows();
    };
    on('pointermove', (event) => event.pointerId === pointerId && goes(event));
    on('pointerup', (event) => {
        if (event.pointerId !== pointerId) return;
        // It may be let go further on than the last move that was told of.
        goes(event);
        ends(true);
    });
    on('pointercancel', (event) => event.pointerId === pointerId && ends(false));
    on('blur', (event) => event.target === window && ends(false));
    on('keydown', (event) => {
        if (event.key !== 'Escape') return;
        event.stopPropagation();
        ends(false);
    });

    return () => ends(false);
}

/** How long nobody types before something is looked for, in milliseconds. WordPress's own number. */
const WAITS = 500;

/** What a box offers, as a line with something to tick. Two that are called the same are told apart by where they are. */
function choice({ depth = 0, title, url, state }, one, all) {
    const isOneOfMany = all.filter((other) => other.title === title).length > 1;

    return make(
        'li',
        { className: `menu-choice-depth-${Math.min(depth, 4)}` },
        make(
            'label',
            {},
            make('input', { type: 'checkbox' }),
            ' ',
            make('bdi', {}, title),
            isOneOfMany && url && make('span', { className: 'choice-at' }, ' ', make('bdi', {}, url)),
            state && make('span', { className: 'post-state' }, ` — ${state}`),
        ),
    );
}

/** A box beside the menu. What it offers is asked for when it is opened, and what is ticked there is added. */
function box(element, { at, site, structure }) {
    const asks = element.dataset.box;
    const get = (selector) => element.querySelector(selector);
    const [list, says, search, pages, add, all] = [
        '.categorychecklist',
        '.tabs-panel-says',
        '.quick-search',
        '.add-menu-item-pagelinks',
        '.submit-add-to-menu',
        '.select-all input',
    ].map(get);
    let [show, page, chosen] = ['first', 1, []];
    let asked, waits;

    const inputs = () => [...list.querySelectorAll('input')];
    const count = () => {
        const ticked = inputs().filter((input) => input.checked).length;
        add.disabled = !ticked;
        all.disabled = !chosen.length;
        all.checked = ticked > 0 && ticked === chosen.length;
    };
    const fill = ({ choices = [], page: shown = 1, pages: many = 1 }, text) => {
        [chosen, page] = [choices, shown];
        list.replaceChildren(...choices.map(choice));
        pages.hidden = many <= 1;
        pages.querySelector('span').textContent = `${shown} of ${many}`;
        const [before, next] = pages.querySelectorAll('button');
        [before.disabled, next.disabled] = [shown <= 1, shown >= many];
        says.textContent = text ?? (choices.length ? '' : 'No items.');
        count();
    };
    const load = async () => {
        clearTimeout(waits);
        asked?.abort();
        asked = new AbortController();
        const own = asked;
        const typed = search.value.trim();
        if (show === 'search' && [...typed].length < 2) return fill({}, typed && 'Type at least two characters.');
        const what = { first: '', all: `&show=all&page=${page}`, search: `&lookup=choices&s=${encodeURIComponent(typed)}` }[show];
        element.setAttribute('aria-busy', 'true');
        const answer = await ask(`${at}/choices?${asks}${what}`, { signal: own.signal });
        // Something else was asked for since.
        if (asked !== own) return;
        element.removeAttribute('aria-busy');
        if (answer.ok) {
            const many = answer.said.choices.length;
            const found = `${many || 'No'} result${many === 1 ? '' : 's'} found.`;

            return fill(answer.said, show === 'search' ? found : undefined);
        }
        fill({}, why(answer, 'nothing could be looked up'));
        asked = undefined;
    };

    list.addEventListener('change', count);
    all.addEventListener('change', () => {
        for (const input of inputs()) input.checked = all.checked;
        count();
    });
    add.addEventListener('click', () => {
        const ticked = inputs().flatMap((input, one) => (input.checked ? [chosen[one]] : []));
        const added = structure.add(ticked);
        for (const input of inputs()) input.checked = false;
        count();
        const what = added === 1 ? `“${called(ticked[0])}” is` : `${added} items are`;
        says.textContent = added < ticked.length ? `A menu has ${structure.most} items at most: ${ticked.length - added} found no room.` : `${what} at the bottom of the menu now.`;
    });
    if (!asks) return fill({ choices: site });

    for (const tab of element.querySelectorAll('[data-show]')) {
        tab.addEventListener('click', () => {
            [show, page] = [tab.dataset.show, 1];
            for (const one of element.querySelectorAll('[data-show]')) one.setAttribute('aria-pressed', one === tab);
            search.closest('p').hidden = show !== 'search';
            if (show === 'search') search.focus();
            void load();
        });
    }
    for (const turns of pages.querySelectorAll('button')) {
        turns.addEventListener('click', () => {
            page += Number(turns.dataset.page);
            void load();
        });
    }
    search.addEventListener('input', () => {
        clearTimeout(waits);
        waits = setTimeout(load, WAITS);
    });
    search.addEventListener('keydown', (event) => {
        if (event.key === 'Enter') void load();
    });
    const opened = () => element.open && !asked && void load();
    element.addEventListener('toggle', opened);
    opened();

    return () => {
        clearTimeout(waits);
        asked?.abort();
    };
}

/** A host's name that somebody typed without anything in front of it. */
const A_HOST = /^[\p{L}\p{N}-]+(\.[\p{L}\p{N}-]+)+([/?#:]|$)/u;

/** The box for an address that somebody types. */
function links(element, { structure }) {
    const form = element.querySelector('form');
    const [address, words] = form.querySelectorAll('input');
    form.addEventListener('submit', (event) => {
        event.preventDefault();
        // The admin's own forms are sent: this one isn't.
        event.stopPropagation();
        const typed = address.value.trim();
        const link = { leads_to: 'link', address: A_HOST.test(typed) ? `https://${typed}` : typed };
        // A link that was given no text shows its address, as in WordPress.
        link.words = words.value.trim() || link.address;
        if (!link.words) return address.focus();
        if (!structure.add([link])) return structure.tell(`A menu has ${structure.most} items at most.`);
        form.reset();
        address.focus();
        structure.tell('Menu item added');
    });
}

const DELETES = 'You are about to permanently delete this menu. What its items lead to stays as it is.';

/** The page with one menu. */
function editor(root, unsaved) {
    const { at } = root.dataset;
    const state = JSON.parse(root.dataset.state);
    const form = root.querySelector('#update-nav-menu');
    const [name, nameIsWrong, says] = ['#menu-name', '#menu-name-wrong', '.nav-menu-says'].map((one) => root.querySelector(one));
    const ticks = [...form.querySelectorAll('[data-place]')];
    /** The menu as the server had it when somebody here last heard of it, and the one that each place showed then. */
    let known = state.menu;
    const shown = Object.fromEntries(ticks.map(({ dataset }) => [dataset.place, Number(dataset.shown) || null]));
    let isSaving = false;
    let first;

    const items = () => structure.menu.items.map(({ leads_to, id, of, address, words, new_tab, level }) => ({ leads_to, id, of, address, words, new_tab, level }));
    const places = () => Object.fromEntries(ticks.map((tick) => [tick.dataset.place, { shown: shown[tick.dataset.place], ticked: tick.checked }]));
    const held = () => JSON.stringify([name.value, items(), ticks.map((tick) => tick.checked)]);
    const changed = () => unsaved(held() !== first);
    const structure = new Structure(root, state, () => changed());
    first = held();

    /** Says beside the button what became of a save, and what can be done about it. */
    const say = (text, ...more) => {
        says.replaceChildren(make('p', {}, text), make('p', { hidden: !more.length }, ...more.flatMap((one) => [one, ' '])));
        says.hidden = false;
    };
    const elsewhere = (label) => make('a', { href: known ? `${at}?menu=${known.id}` : at, target: '_blank', rel: 'noopener' }, label);

    /** Has each field say what is wrong with it. The first one is where the person goes on. */
    const point = (errors) => {
        const wrong = [];
        for (const [key, [text]] of Object.entries(errors)) {
            const [, place, part] = /^items\.(\d+)\.(\w+)$/.exec(key) ?? [];
            const item = structure.menu.items[place];
            const field = item && (structure.rows.get(item).panel ?? structure.open(item)).fields[part];
            if (field) wrong.push({ place: Number(place), text, ...field });
            else if (key === 'name') wrong.push({ place: -1, text, input: name, wrong: nameIsWrong });
        }
        wrong.sort((one, other) => one.place - other.place);
        for (const { input, wrong: line, text } of wrong) {
            [line.textContent, line.hidden] = [text, false];
            input.setAttribute('aria-invalid', 'true');
        }
        say(errors.items?.[0] ?? "The menu isn't saved yet. What is wrong is said at its field.");
        wrong[0]?.input.focus();
    };
    /** Somebody else came first. What they did stands until whoever is here says otherwise. */
    const cameFirst = ({ message, version, gone, places: now }) => {
        if (gone) {
            known = null;
            for (const place of Object.keys(shown)) shown[place] = null;
            say(message, button('Save it as a new menu', save));
        } else if (now) {
            Object.assign(shown, now);
            say(message, button('Show this menu there', save));
        } else {
            known = { ...known, version };
            say(message, button('Save mine in its place', save), elsewhere('See the menu as it is now'));
        }
    };
    async function save() {
        if (isSaving) return;
        isSaving = true;
        says.hidden = true;
        form.setAttribute('aria-busy', 'true');
        const answer = await ask(at, { body: { ...known, name: name.value, items: items(), places: places() } });
        isSaving = false;
        form.removeAttribute('aria-busy');
        const { ok, status, first: does, said } = answer;
        if (ok) {
            unsaved(false);
            visit(root, said.to);
        } else if (said.errors) point(said.errors);
        else if (status === 409 && !('nothing_changed' in said)) cameFirst(said);
        else say(why(answer), ...(does ? [elsewhere(does === 'code' ? 'Type the code' : 'Sign in')] : []));
    }

    form.addEventListener('submit', (event) => {
        event.preventDefault();
        void save();
    });
    form.addEventListener('change', changed);
    name.addEventListener('input', () => {
        nameIsWrong.hidden = true;
        name.removeAttribute('aria-invalid');
        changed();
    });
    const select = root.querySelector('.select-menu');
    select?.addEventListener('submit', (event) => {
        event.preventDefault();
        visit(root, `${at}?menu=${select.elements.menu.value}`);
    });
    root.querySelector('#delete-nav-menu')?.addEventListener('submit', (event) => {
        if (!confirm(DELETES)) event.preventDefault();
    });
    const ends = [...root.querySelectorAll('[data-box]')].map((element) =>
        (element.dataset.box === 'link' ? links : box)(element, { at, site: state.site, structure }),
    );

    return () => {
        structure.drops?.();
        for (const end of ends) end?.();
    };
}

/** The page with every place. */
function locations(root, unsaved) {
    const selects = [...root.querySelectorAll('select')];
    const was = selects.map(({ value }) => value);
    root.addEventListener('change', () => unsaved(selects.some(({ value }, one) => value !== was[one])));
}

export default function (page, { unsaved }) {
    const root = page.querySelector('.nav-menus');

    return (root.dataset.state ? editor : locations)(root, unsaved);
}
