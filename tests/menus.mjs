// Where an item of a menu can go on the screen Appearance → Menus, with all that stands below it: node --test tests/menus.mjs
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { Menu } from '../resources/menus/menus.js';

/** A menu from its items, each indented by how many stand above it: `a, -b, --c`. */
const menu = (items, mostLevels) => {
    const read = (item) => ({ level: /^-*/.exec(item)[0].length, name: item.replace(/^-*/, '') });

    return new Menu(items.split(', ').map(read), mostLevels);
};
const said = ({ items }) => items.map(({ level, name }) => '-'.repeat(level) + name).join(', ');
const at = ({ items }, wanted) => items.findIndex(({ name }) => name === wanted);

/** The menu after the item `name` went one way, or `undefined` where that isn't open to it. */
const after = (items, name, way, mostLevels) => {
    const one = menu(items, mostLevels);
    const step = one.ways(at(one, name))[way];
    if (!step) return undefined;
    one.go(at(one, name), step);

    return said(one);
};

test('up is in front of the item above, on the level of that one', () => {
    assert.equal(after('a, b, c', 'b', 'up'), 'b, a, c');
    assert.equal(after('a, b, -c, d', 'b', 'up'), 'b, -c, a, d');
    assert.equal(after('a, -b, -c', 'c', 'up'), 'a, -c, -b');
    assert.equal(after('a, -b, --c, d', 'd', 'up'), 'a, -b, --d, --c');
    // In front of one at the top it stays below whatever stands there.
    assert.equal(after('a, b, -c', 'c', 'up'), 'a, -c, b');
    assert.equal(after('a, -b', 'b', 'up'), 'b, a');
    assert.equal(after('a, b', 'a', 'up'), undefined);
});

test('down is behind the next item, or its first item where that one has some', () => {
    assert.equal(after('a, b, c', 'a', 'down'), 'b, a, c');
    assert.equal(after('a, -b, c, d', 'a', 'down'), 'c, a, -b, d');
    assert.equal(after('a, b, -c', 'a', 'down'), 'b, -a, -c');
    assert.equal(after('a, -b, c, d', 'b', 'down'), 'a, c, -b, d');
    assert.equal(after('a, b', 'a', 'down'), 'b, a');
    assert.equal(after('a, b', 'b', 'down'), undefined);
    assert.equal(after('a, -b', 'a', 'down'), undefined);
});

test('right is under the one before it, and left is behind that one and all that it has', () => {
    assert.equal(after('a, b, c', 'b', 'right'), 'a, -b, c');
    assert.equal(after('a, -b, c, -d', 'c', 'right'), 'a, -b, -c, --d');
    assert.equal(after('a, b', 'a', 'right'), undefined);
    assert.equal(after('a, -b', 'b', 'right'), undefined);
    assert.equal(after('a, -b, -c, d', 'b', 'left'), 'a, -c, b, d');
    assert.equal(after('a, -b, --c, --d, -e', 'c', 'left'), 'a, -b, --d, -c, -e');
    assert.equal(after('a, b', 'b', 'left'), undefined);
});

test('to the top goes with all that is below', () => {
    assert.equal(after('a, b, -c, --d, e', 'c', 'top'), 'c, -d, a, b, e');
    assert.equal(after('a, b', 'a', 'top'), undefined);
});

test('no item goes deeper than there are levels, with what is below it', () => {
    assert.equal(after('a, -b, --c, d', 'd', 'right', 3), 'a, -b, --c, -d');
    assert.equal(after('a, b, -c, --d', 'b', 'right', 3), undefined);
    // Nor into a place where it would be too deep: it goes past it.
    assert.equal(after('a, -b, --c, d, -e', 'd', 'up', 3), 'a, -d, --e, -b, --c');
    assert.equal(after('a, -b, c, -d, --e, f', 'a', 'down', 2), 'c, -d, --e, a, -b, f');
    assert.equal(after('a, -b, c, -d, e', 'a', 'down', 2), 'c, -d, a, -b, e');
});

test('under another one, and at the top, an item comes last', () => {
    const under = (items, name, parent) => {
        const one = menu(items);
        one.go(at(one, name), one.under(at(one, name), at(one, parent)));

        return said(one);
    };
    assert.equal(under('a, -b, c, d', 'c', 'a'), 'a, -b, -c, d');
    assert.equal(under('a, -b, c', 'a', 'c'), 'c, -a, --b');
    assert.equal(under('a, -b, --c, d', 'c', 'a'), 'a, -b, -c, d');
    assert.equal(under('a, -b, c', 'b', 'nobody'), 'a, c, b');
    // Under none that is below it, and none where it would be too deep.
    const one = menu('a, -b, --c, d, e', 4);
    const parents = (name) => one.parents(at(one, name)).map((parent) => one.items[parent].name);
    assert.deepEqual(parents('a'), ['d', 'e']);
    assert.deepEqual(parents('b'), ['a', 'd', 'e']);
    assert.deepEqual(parents('e'), ['a', 'b', 'c', 'd']);
});

test('the order counts those side by side', () => {
    const among = (items, name, place) => {
        const one = menu(items);
        one.go(at(one, name), one.among(at(one, name), place));

        return said(one);
    };
    assert.equal(among('a, -b, c, -d, e', 'a', 1), 'c, -d, a, -b, e');
    assert.equal(among('a, -b, c, -d, e', 'a', 2), 'c, -d, e, a, -b');
    assert.equal(among('a, -b, c, -d, e', 'e', 0), 'e, a, -b, c, -d');
    assert.equal(among('a, -b, -c, -d, e', 'b', 2), 'a, -c, -d, -b, e');
    assert.equal(among('a, -b', 'b', 0), 'a, -b');
    assert.equal(among('a, -b, -c, d', 'b', 1), 'a, -c, -b, d');
    assert.deepEqual(menu('a, -b, --c, -d, e').siblings(1), [1, 3]);
});

test('where it is dropped it is as deep as it is held, as far as that place can be', () => {
    const near = (items, name, to, level, mostLevels) => {
        const one = menu(items, mostLevels);
        const step = one.near(at(one, name), to, level);
        if (!step) return undefined;
        one.go(at(one, name), step);

        return said(one);
    };
    assert.equal(near('a, b, c', 'c', 1, 0), 'a, c, b');
    assert.equal(near('a, b, c', 'c', 1, 4), 'a, -c, b');
    assert.equal(near('a, b, c', 'c', 0, 4), 'c, a, b');
    // Between an item and the first below it there is one level.
    assert.equal(near('a, -b, c', 'c', 1, 0), 'a, -c, -b');
    assert.equal(near('a, -b, c', 'c', 2, -3), 'a, -b, c');
    assert.equal(near('a, -b, --c, d, -e', 'd', 2, 2, 3), undefined);
});

test('what is below an item that is taken out takes its place', () => {
    const without = (items, name) => {
        const one = menu(items);
        one.remove(at(one, name));

        return said(one);
    };
    assert.equal(without('a, -b, --c, -d, e', 'a'), 'b, -c, d, e');
    assert.equal(without('a, -b, --c, -d, e', 'b'), 'a, -c, -d, e');
    assert.equal(without('a', 'a'), '');
});

/** Numbers that are the same in each run. */
function numbers(seed) {
    let state = seed;

    return (below) => {
        state = (state * 48_271) % 2_147_483_647;

        return state % below;
    };
}

test('whatever somebody does, each item stands right, and none that stays gets another one to stand under', () => {
    const any = numbers(20_270_102);
    for (let round = 0; round < 3000; round += 1) {
        const mostLevels = 2 + any(4);
        const one = new Menu([], mostLevels);
        for (let name = 0, count = 1 + any(12); name < count; name += 1) {
            const above = one.items.at(-1)?.level ?? -1;
            one.items.push({ name, level: any(Math.min(above + 2, mostLevels)) });
        }
        const before = said(one);
        const parents = () => new Map(one.items.map((item, place) => [item, one.items[one.parent(place)]]));
        const which = any(one.items.length);
        const item = one.items[which];
        const block = one.items.slice(which, one.end(which));
        const stand = parents();
        const open = [...Object.values(one.ways(which)), ...[-1, ...one.parents(which)].map((parent) => one.under(which, parent))];
        open.push(one.among(which, any(one.siblings(which).length)), one.near(which, any(one.items.length - block.length + 1), any(6)));
        const step = open.filter(Boolean)[any(open.filter(Boolean).length)];
        one.go(which, step);

        const what = `${before} → ${said(one)} by ${JSON.stringify(step)} of ${which}, ${mostLevels} levels`;
        assert.equal(one.items.length, stand.size, what);
        assert.deepEqual(one.items.slice(one.items.indexOf(item), one.items.indexOf(item) + block.length), block, what);
        one.items.forEach(({ level }, place) => {
            assert.ok(level >= 0 && level < mostLevels && level <= (one.items[place - 1]?.level ?? -1) + 1, what);
        });
        for (const [other, parent] of parents()) if (other !== item) assert.equal(parent, stand.get(other), what);
    }
});
