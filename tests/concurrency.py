"""Requests at the same moment, and a client that hangs up, on a database server.

A change to an entry holds the entry's row and reads again, behind that lock, who is asking and what
the entry is. Nothing but real requests on a real server shows that working, so this sends them. In
most rounds a second database session holds the entry's row first, the request arrives and waits for
it, the session changes something and lets go, and the request then has to find the change.

    python3 tests/concurrency.py <site url> '<command that runs SQL>' [rounds] [scenarios]

`scenarios` names the ones to run, by their functions' names with commas between: every one when it is
left out, which is how `./test-all.sh` runs it.

It runs against the application `e2e/serve.sh` starts, with the test accounts' password in
`E2E_PASSWORD`, and exits 1 if any round ends wrong. `./test-all.sh` runs it on PostgreSQL, MySQL
and MariaDB. With `CONTENT_E2E_LOG` naming the file the application's log is written to, the last
scenario also looks for the line each change leaves.

Every row it reads or changes is one it made in this run, found by the title or the id it gave it.
"""
import http.cookiejar
import json
import os
import random
import shlex
import socket
import struct
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

BASE = sys.argv[1]
SQL = shlex.split(sys.argv[2])
ROUNDS = int(sys.argv[3]) if len(sys.argv) > 3 else 4
ONLY = set(sys.argv[4].split(",")) if len(sys.argv) > 4 else None
PASSWORD = os.environ.get("E2E_PASSWORD", "")
if not PASSWORD:
    sys.exit("Set E2E_PASSWORD to the password e2e/serve.sh gave the test accounts.")
LOG = os.environ.get("CONTENT_E2E_LOG")
# What this run's titles start with, so that it reads and counts only rows of its own.
RUN = "c" + uuid.uuid4().hex[:8]
TABLE = "content_entries"
# How long a holder keeps an entry's row, and how long after it took the row the request is sent.
HELD, HEAD_START = 1.6, 0.5


def sql(statement):
    done = subprocess.run(SQL + [statement], capture_output=True, text=True, check=True)
    return [line for line in done.stdout.splitlines() if line.strip()]


def one(statement):
    return sql(statement)[0].strip()


POSTGRES = "PostgreSQL" in one("select version()")
MARIADB = "MariaDB" in one("select version()")


def deadlocks():
    """How many times the server has ended a transaction to break a deadlock, by its own count."""
    if POSTGRES:
        # A session's counts reach the server's totals within a second of its going idle.
        time.sleep(1.5)
        return int(one("select deadlocks from pg_stat_database where datname = current_database()"))
    if MARIADB:
        return int(one("select variable_value from information_schema.global_status "
                       "where variable_name = 'Innodb_deadlocks'"))
    return int(one("select count from information_schema.innodb_metrics where name = 'lock_deadlocks'"))


def holding(entry, change, held=None):
    """One statement that takes the entry's row, waits, makes `change` and lets go."""
    held = HELD if held is None else held
    if POSTGRES:
        return (f"begin; select id from {TABLE} where id = {entry} for update; select pg_sleep({held}); "
                f"{change}; commit;")
    return (f"start transaction; select id from {TABLE} where id = {entry} for update; do sleep({held}); "
            f"{change}; commit;")


def client():
    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, *args, **kwargs):
            return None

    jar = http.cookiejar.CookieJar()
    session = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar), NoRedirect)
    session.jar = jar
    return session


def call(session, method, path, form=None):
    """The status of the answer, and where it sends the browser."""
    data = urllib.parse.urlencode(form, doseq=True).encode() if form is not None else None
    request = urllib.request.Request(BASE + path, data=data, method=method)
    request.add_header("Sec-Fetch-Site", "same-origin")
    request.add_header("Origin", BASE)
    try:
        answer = session.open(request)
        return answer.status, answer.headers.get("Location", "")
    except urllib.error.HTTPError as error:
        return error.code, error.headers.get("Location", "")


def version():
    """The asset version an Inertia client of the admin sends, read from the sign-in page."""
    page = urllib.request.urlopen(BASE + "/admin/login").read().decode()
    start = page.index('"version":"') + len('"version":"')
    return page[start:page.index('"', start)].replace("\\/", "/")


VERSION = version()


def inertia(session, path):
    """An admin page's props, as the admin's own page receives them."""
    request = urllib.request.Request(BASE + path)
    request.add_header("X-Inertia", "true")
    request.add_header("X-Inertia-Version", VERSION)
    return json.loads(session.open(request).read().decode())["props"]


def opens(session, path):
    """The status an admin page answers with."""
    request = urllib.request.Request(BASE + path)
    request.add_header("X-Inertia", "true")
    request.add_header("X-Inertia-Version", VERSION)
    try:
        return session.open(request).status
    except urllib.error.HTTPError as error:
        return error.code


def login(email):
    # The sign-in limits are kept in the cache table, and these rounds sign in more often than a person does.
    sql("delete from cache")
    session = client()
    call(session, "GET", "/admin/login")
    status, _ = call(session, "POST", "/admin/login", {"email": email, "password": PASSWORD})
    assert status in (302, 303), (email, status)
    return session


def hang_up(session, method, path, form, after):
    """Sends a request and leaves `after` seconds later without waiting for the answer, as a client whose
    connection drops does. The server stops that request's handler where it stands."""
    data = urllib.parse.urlencode(form, doseq=True).encode()
    request = urllib.request.Request(BASE + path, data=data, method=method)
    session.jar.add_cookie_header(request)
    address = urllib.parse.urlsplit(BASE)
    head = (f"{method} {path} HTTP/1.1\r\nHost: {address.netloc}\r\nOrigin: {BASE}\r\n"
            f"Sec-Fetch-Site: same-origin\r\nCookie: {request.get_header('Cookie')}\r\n"
            f"Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {len(data)}\r\n\r\n")
    connection = socket.create_connection((address.hostname, address.port))
    connection.sendall(head.encode() + data)
    time.sleep(after)
    # Closed at once, with nothing left to wait for: the server sees the connection reset.
    connection.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
    connection.close()


def fields(title, status="draft", **more):
    form = {"values[title]": title, "values[status]": status}
    form.update({f"values[{key}]": value for key, value in more.items()})
    return form


def add(session, title, status="draft", screen="posts", **more):
    status_code, location = call(session, "POST", f"/admin/{screen}", fields(title, status, **more))
    assert status_code in (302, 303) and location.endswith(f"/admin/{screen}"), (title, status_code, location)
    return int(one(f"select id from {TABLE} where title = '{title}'"))


def row(entry):
    """The entry's title, status and parent, as the table has them now."""
    found = sql(f"select concat(title, '|', status, '|', coalesce(parent_id, 0)) from {TABLE} where id = {entry}")
    if not found:
        return None
    title, status, parent = found[0].rsplit("|", 2)
    return title, status, int(parent)


def while_held(entry, change, request):
    """Holds the entry's row in a session of its own, sends `request` while it is held, has the session
    make `change` and let go, and returns what the request was answered."""
    holder = threading.Thread(target=sql, args=(holding(entry, change),))
    holder.start()
    time.sleep(HEAD_START)
    started = time.monotonic()
    answer = request()
    waited = time.monotonic() - started
    holder.join()
    # The request was sent while the row was held. If it came back at once, it never asked for the row,
    # and the round would prove nothing.
    assert waited > (HELD - HEAD_START) / 2, f"the request did not wait for the entry's row ({waited:.2f}s)"
    return answer


PEOPLE = {email: int(one(f"select id from accounts where email = '{email}'"))
          for email in ("admin@example.test", "editor@example.test", "author@example.test",
                        "contributor@example.test")}
CY = PEOPLE["contributor@example.test"]
HASH = one(f"select password from accounts where id = {CY}")
wrong = []


def expect(scenario, what, got, wanted):
    if got != wanted:
        wrong.append(f"{scenario}: {what} is {got!r}, and should be {wanted!r}")


def published_while_a_save_waits(number):
    """An editor publishes a contributor's draft while the contributor's save waits for it. A contributor
    may not touch what is published: the save, and the bulk action, are refused and write nothing."""
    scenario = "a contributor's save and an editor's publishing"
    cys = login("contributor@example.test")
    title = f"{RUN} piece {number}"
    entry = add(cys, title)
    # As a publishing writes it: the status, and the slug the public finds the entry by.
    publish = f"update {TABLE} set status = 'publish', public_slug = slug where id = {entry}"

    answer = while_held(entry, publish, lambda: call(cys, "PUT", f"/admin/posts/{entry}/edit", fields("Changed live")))
    expect(scenario, "the save's answer", answer[0], 403)
    expect(scenario, "the entry", row(entry), (title, "publish", 0))

    sql(f"update {TABLE} set status = 'draft' where id = {entry}")
    trash = {"action": "trash", "ids[]": [str(entry)]}
    answer = while_held(entry, publish, lambda: call(cys, "POST", "/admin/posts/bulk", trash))
    expect(scenario, "the bulk action's answer", answer[0], 403)
    expect(scenario, "the entry after the bulk action", row(entry), (title, "publish", 0))

    # And an entry that, while they wait, becomes a row this version doesn't know is from then on not
    # its author's to see: the save finds nothing to save to, and the bulk action passes it over.
    other = f"{RUN} piece {number} b"
    own = add(cys, other)
    unknown = f"update {TABLE} set status = 'archived' where id = {own}"
    answer = while_held(own, unknown, lambda: call(cys, "PUT", f"/admin/posts/{own}/edit", fields("Changed live")))
    expect(scenario, "the save's answer for an entry made unknown meanwhile", answer[0], 404)
    expect(scenario, "the entry made unknown", row(own), (other, "archived", 0))
    sql(f"update {TABLE} set status = 'draft' where id = {own}")
    answer = while_held(own, unknown, lambda: call(cys, "POST", "/admin/posts/bulk",
                                                   {"action": "trash", "ids[]": [str(own)]}))
    expect(scenario, "the bulk action's answer for an entry made unknown meanwhile", answer[0], 302)
    expect(scenario, "the entry made unknown, after the bulk action", row(own), (other, "archived", 0))


def changed_while_a_form_was_open(number):
    """An editor's save comes from a form that showed the entry as it was. While the save waits, the entry
    is changed. The admin's own look at the form, before the lock, still found it as shown: only the look
    behind the lock can tell, and it saves nothing."""
    scenario = "a form that is old by the time it holds the entry"
    eves = login("editor@example.test")
    title = f"{RUN} minutes {number}"
    entry = add(eves, title)
    edit = f"/admin/posts/{entry}/edit"
    seen = inertia(eves, edit)["seen"]
    form = fields("Saved from the old form")
    form["seen"] = seen
    change = f"update {TABLE} set title = '{title} amended' where id = {entry}"

    status, location = while_held(entry, change, lambda: call(eves, "PUT", edit, form))
    expect(scenario, "the save's answer", (status, location.endswith(edit)), (302, True))
    expect(scenario, "the entry", row(entry), (f"{title} amended", "draft", 0))
    notice = inertia(eves, edit)["admin"]["notice"] or {}
    expect(scenario, "what the person is told", notice.get("kind"), "error")

    # And an entry moved to the Trash while the save waits is no longer there to save to.
    trashed = f"update {TABLE} set status = 'trash', trashed_status = 'draft' where id = {entry}"
    answer = while_held(entry, trashed, lambda: call(eves, "PUT", edit, fields("Out of the Trash")))
    expect(scenario, "the answer for an entry trashed meanwhile", answer[0], 404)
    expect(scenario, "the trashed entry", row(entry), (f"{title} amended", "trash", 0))


def standing_lost_while_a_save_waits(number):
    """While a contributor's save waits, their role is taken away; and, another time, their password is set
    anew, which is how a session is taken from whoever holds it. Either way the save is refused."""
    scenario = "a save by someone who lost their standing while it waited"
    cys = login("contributor@example.test")
    title = f"{RUN} own {number}"
    entry = add(cys, title)
    save = lambda: call(cys, "PUT", f"/admin/posts/{entry}/edit", fields("Saved all the same"))
    role = one(f"select concat(role_id, '|', model_type) from model_has_roles where model_id = {CY}")
    role_id, model_type = role.split("|", 1)

    try:
        answer = while_held(entry, f"delete from model_has_roles where model_id = {CY}", save)
    finally:
        sql(f"insert into model_has_roles (role_id, model_type, model_id) values ({role_id}, '{model_type}', {CY})")
    expect(scenario, "the answer after the role went", answer[0], 403)
    expect(scenario, "the entry after the role went", row(entry), (title, "draft", 0))

    cys = login("contributor@example.test")
    save = lambda: call(cys, "PUT", f"/admin/posts/{entry}/edit", fields("Saved all the same"))
    try:
        answer = while_held(entry, f"update accounts set password = 'set-anew-by-a-manager' where id = {CY}", save)
    finally:
        sql(f"update accounts set password = '{HASH}' where id = {CY}")
    expect(scenario, "the answer after the password was set anew", answer[0], 403)
    expect(scenario, "the entry after the password was set anew", row(entry), (title, "draft", 0))


def at_once(count, send):
    """Sends `send(number)` `count` times at the same moment, and returns the answers."""
    answers = []
    gate = threading.Barrier(count)

    def one_of_them(number):
        gate.wait()
        answers.append(send(number))

    threads = [threading.Thread(target=one_of_them, args=(number,)) for number in range(count)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    return answers


def many_adds_of_one_title(number):
    """Twelve posts with one title, published at the same moment. Each one that is added has a slug of
    its own; one that lost its slug to another in the same instant is told so and adds nothing; none
    fails. Twelve drafts of one title are all added, under the one slug: a draft has no address yet."""
    scenario = "twelve posts of one title at once"
    eves = login("editor@example.test")
    title = f"{RUN} same {number}"
    answers = at_once(12, lambda _: call(eves, "POST", "/admin/posts", fields(title, "publish")))
    added = sum(1 for status, location in answers if status == 302 and location.endswith("/admin/posts"))
    told = sum(1 for status, location in answers if status == 302 and location.endswith("/admin/posts/new"))
    slugs = sql(f"select public_slug from {TABLE} where title = '{title}'")
    expect(scenario, "every answer is an add or a message", added + told, 12)
    expect(scenario, "the rows are the adds that were answered", len(slugs), added)
    expect(scenario, "no two share a slug", len(set(slugs)), len(slugs))
    if added == 0:
        wrong.append(f"{scenario}: not one of the twelve was added")

    drafts = f"{RUN} drafts {number}"
    answers = at_once(12, lambda _: call(eves, "POST", "/admin/posts", fields(drafts)))
    expect(scenario, "twelve drafts are twelve adds", sum(1 for status, location in answers
                                                         if status == 302 and location.endswith("/admin/posts")), 12)
    expect(scenario, "the drafts' slugs", sorted(set(sql(f"select slug from {TABLE} where title = '{drafts}'"))),
           [drafts.lower().replace(" ", "-")])


def above(page):
    """The pages above `page`, nearest first, as the table has them now: no further than twenty."""
    line, at = [], page
    while len(line) < 20:
        at = row(at)[2]
        if at == 0:
            break
        line.append(at)
    return line


MOVES_AT_ONCE = 6


def pages_moved_under_each_other(number):
    """Pages moved under each other at the same moment: two that each ask to go under the other, three
    in a ring, and a line that two moves at once would make deeper than ten levels.

    A move holds its own page's row and then the line of pages above the parent it asks for. So of two
    moves that would close a loop, the second waits for the first and then finds its own page in that
    line, or the database ends one of them and it is run again, and then finds the same. Either way one
    of them is refused, and no page is ever its own ancestor. A review found loops in 13 to 20 of 20
    such tries while nothing held the tree: here each shape is sent several times a round, and a single
    loop is a round that ended wrong. Returns how many of the moves were made."""
    scenario = "pages moved under each other at the same moment"
    eves = login("editor@example.test")
    made = 0
    for take in range(MOVES_AT_ONCE):
        for size in (2, 3):
            titles = [f"{RUN} ring {number} {take} {size} {place}" for place in range(size)]
            pages = [add(eves, title, "publish", "pages") for title in titles]
            # Each asks to go under the next, and the last under the first.
            answers = at_once(size, lambda which: call(
                eves, "PUT", f"/admin/pages/{pages[which]}/edit",
                fields(titles[which], "publish", parent=str(pages[(which + 1) % size]))))
            expect(scenario, f"the answers to {size} moves", sorted(status for status, _ in answers), [302] * size)
            lines = [above(page) for page in pages]
            moved = sum(1 for line in lines if line)
            made += moved
            expect(scenario, f"no page of the {size} is its own ancestor",
                   any(page in line for page, line in zip(pages, lines)), False)
            # All but one of a ring can be made; at least one is.
            expect(scenario, f"how many of the {size} moves were made ({moved})", 1 <= moved < size, True)
            for path in ("/admin/pages", "/admin/pages/new", f"/admin/pages/{pages[0]}/edit"):
                expect(scenario, f"{path} after the moves", opens(eves, path), 200)
    # Two lines of five levels each: the top of each is moved under the bottom of the other. One move
    # alone makes a line of ten, which is the most there may be; both would make a loop.
    for take in range(2):
        lines = []
        for which in range(2):
            line = []
            for level in range(5):
                parent = str(line[-1]) if line else ""
                line.append(add(eves, f"{RUN} deep {number} {take} {which} {level}", "draft", "pages", parent=parent))
            lines.append(line)
        answers = at_once(2, lambda which: call(
            eves, "PUT", f"/admin/pages/{lines[which][0]}/edit",
            fields(f"{RUN} deep {number} {take} {which} 0", "draft", parent=str(lines[1 - which][4]))))
        expect(scenario, "the answers to the two deep moves", sorted(status for status, _ in answers), [302, 302])
        for line in lines:
            walked = above(line[4])
            expect(scenario, f"a line is ten levels at most ({len(walked) + 1})", len(walked) + 1 <= 10, True)
            expect(scenario, "the bottom of a line is not above itself", line[4] in walked, False)
    return made


def a_move_waits_for_the_line_above_its_parent_and_for_no_other_page(number):
    """While another session holds the row of one page: a second page is moved under a third, and a page
    is deleted, and neither waits, because neither asks for that row. Then a page is moved under the held
    page, and a page is added under it: each waits until the row is let go, since a move holds the line
    above the parent it asks for, and is then made."""
    scenario = "a page moved while another page's row is held"
    eves = login("editor@example.test")
    held, moved_page, other, doomed = (add(eves, f"{RUN} tree {number} {name}", "draft", "pages")
                                       for name in ("held", "moved", "other", "doomed"))
    call(eves, "POST", "/admin/pages/bulk", {"action": "trash", "ids[]": [str(doomed)]})
    # Held for longer than two requests take on any machine.
    holder = threading.Thread(target=sql, args=(holding(held, "select 1", 4),))
    holder.start()
    time.sleep(HEAD_START)
    started = time.monotonic()
    title = f"{RUN} tree {number} moved"
    answers = [
        call(eves, "PUT", f"/admin/pages/{moved_page}/edit", fields(title, parent=str(other))),
        call(eves, "POST", "/admin/pages/bulk", {"action": "delete", "ids[]": [str(doomed)]}),
    ]
    waited = time.monotonic() - started
    still_held = holder.is_alive()
    expect(scenario, "the answers of what asks nothing of the held page", [status for status, _ in answers],
           [302, 302])
    expect(scenario, "the moved page's parent", row(moved_page)[2], other)
    expect(scenario, f"both were answered while the row was still held ({waited:.2f}s)", still_held, True)
    # Under the held page: these wait for it.
    started = time.monotonic()
    under = at_once(2, lambda which: (
        call(eves, "PUT", f"/admin/pages/{moved_page}/edit", fields(title, parent=str(held))) if which == 0
        else call(eves, "POST", "/admin/pages", fields(f"{RUN} tree {number} new", parent=str(held)))))
    waited_under = time.monotonic() - started
    holder.join()
    expect(scenario, "the answers of a move and an add under the held page", sorted(status for status, _ in under),
           [302, 302])
    # The row is held for four seconds from its taking, and the two were sent well inside the first of
    # them: answers that took two seconds waited for it, and answers that took a moment did not.
    expect(scenario, f"they waited for the row to be let go ({waited_under:.2f}s)", waited_under > 2, True)
    expect(scenario, "the moved page's parent, then", row(moved_page)[2], held)
    expect(scenario, "the new page's parent",
           one(f"select coalesce(parent_id, 0) from {TABLE} where title = '{RUN} tree {number} new'"), str(held))


def a_change_the_database_ends_is_tried_again(number):
    """Two changes that each wait for what the other has: the database ends one of them to let the other
    through. Here another session takes a slug and then asks for the row of an entry whose save, holding
    that row, is waiting for the slug. The save is the one ended. It is tried again, finds the slug
    taken, and publishes the entry under the next: the person is never answered with the database's
    error."""
    scenario = "a save the database ended to break a deadlock"
    eves = login("editor@example.test")
    for attempt in range(3):
        slug = f"{RUN}-dl-{number}-{attempt}"
        holder_of_the_slug = add(eves, f"{RUN} dl {number} {attempt} a", "publish")
        entry = add(eves, f"{RUN} dl {number} {attempt} b")
        # The slug first, then, a second later, the entry's row: by then the save holds that row.
        wait = "select pg_sleep(1)" if POSTGRES else "do sleep(1)"
        start = "begin" if POSTGRES else "start transaction"
        other = (f"{start}; update {TABLE} set slug = '{slug}', public_slug = '{slug}' where id = {holder_of_the_slug}; "
                 f"{wait}; select id from {TABLE} where id = {entry} for update; commit;")
        ended = []

        def the_other_session():
            try:
                sql(other)
            except subprocess.CalledProcessError:
                ended.append("the other session")

        holder = threading.Thread(target=the_other_session)
        holder.start()
        time.sleep(HEAD_START)
        answer = call(eves, "PUT", f"/admin/posts/{entry}/edit", fields(f"{RUN} dl {number} {attempt} b", "publish", slug=slug))
        holder.join()
        if ended:
            # The database chose the other session this time, and the save was never ended.
            continue
        expect(scenario, "the save's answer", answer[0], 302)
        expect(scenario, "the entry's public slug", one(f"select coalesce(public_slug, 'none') from {TABLE} where id = {entry}"),
               f"{slug}-2")
        return
    wrong.append(f"{scenario}: the database never ended the save in three tries, so the round shows nothing")


def planted(title, count, author, kind="post"):
    """`count` drafts by `author`, titled `title` and a number, written straight into the table: two
    hundred adds through the admin would take the round's time. Returns their ids."""
    now = "now() at time zone 'utc'" if POSTGRES else "utc_timestamp(6)"
    month = time.strftime("%Y%m", time.gmtime())
    rows = ", ".join(f"('{kind}', '{title} {place}', '{title.replace(' ', '-')}-{place}', '', '', 'draft', {author}, 0, "
                     f"{now}, {month}, {now}, {now})" for place in range(count))
    sql(f"insert into {TABLE} (type, title, slug, body, excerpt, status, author_id, menu_order, published_at, "
        f"month, created_at, updated_at) values {rows}")
    return [int(entry) for entry in sql(f"select id from {TABLE} where title like '{title} %' order by id")]


# Eight people, each ticking a hundred of the same two hundred posts, eight times.
PILE_PEOPLE, PILE_ENTRIES, PILE_TICKED, PILE_ACTIONS = 8, 200, 100, 8


def bulk_actions_over_the_same_entries_at_once(number):
    """Eight people's Trash and Restore over the same two hundred posts, each action ticking a hundred of
    them in an order of its own, all at the same moment. A bulk action holds the rows it names and no
    others, in the order of their keys, so no two ever each wait for a row the other has: every action is
    answered, none with an error, and the server ends no transaction to break a deadlock.

    This is the load under which they did end each other. On PostgreSQL, with the rows held in the order
    the table gave them: 78 transactions ended and 12 of 120 actions answered with an error (the second
    review's F1). On MySQL and MariaDB, with the order asked for and the server left to choose its own
    way to the rows: 48 and 137 ended. Returns the slowest answer, in seconds."""
    scenario = "bulk actions over the same entries at once"
    people = [login("editor@example.test") for _ in range(PILE_PEOPLE)]
    entries = planted(f"{RUN} pile {number}", PILE_ENTRIES, PEOPLE["editor@example.test"])
    expect(scenario, "the posts planted", len(entries), PILE_ENTRIES)
    before = deadlocks()
    answers = []

    def one_person(which):
        chance = random.Random(1000 * number + which)
        for _ in range(PILE_ACTIONS):
            # Ticked in any order: the order the rows are held in is not the browser's to choose.
            ticked = chance.sample(entries, PILE_TICKED)
            started = time.monotonic()
            status, _ = call(people[which], "POST", "/admin/posts/bulk",
                             {"action": chance.choice(("trash", "restore")), "ids[]": [str(entry) for entry in ticked]})
            answers.append((status, time.monotonic() - started))

    at_once(PILE_PEOPLE, one_person)
    ended = deadlocks() - before
    expect(scenario, "the answers that were not a redirect", [status for status, _ in answers if status != 302], [])
    expect(scenario, "how many actions were answered", len(answers), PILE_PEOPLE * PILE_ACTIONS)
    expect(scenario, "transactions the server ended to break a deadlock", ended, 0)
    slowest = max(took for _, took in answers)
    expect(scenario, f"no action waited long (the slowest took {slowest:.2f}s)", slowest < 5, True)
    left = sql(f"select count(*) from {TABLE} where title like '{RUN} pile {number} %' "
               "and status not in ('draft', 'trash')")
    expect(scenario, "entries left as neither a draft nor in the Trash", left, ["0"])
    return slowest


# A page with two hundred child pages, and six people at it and at them in the same moment.
KIN, KIN_PEOPLE, KIN_TICKED = 200, 6, 60


def a_page_deleted_while_its_child_pages_are_changed(number):
    """A page in the Trash with two hundred child pages is deleted for good while other people move its
    children to the Trash, restore them and save them, and one ticks the page itself beside children whose
    keys are smaller than its own.

    A deletion names the children by the page they are under, because a page may have more of them than a
    statement takes keys, and holds each as it writes it. So it and another change can each hold a row the
    other asks for next, which the order of the keys rules out everywhere else. The database then ends one
    of the two, and that one is run again: every request here is answered, none with an error, the page is
    gone, and each of its children stands under the page's own parent. Returns how many transactions the
    server ended to break a deadlock."""
    scenario = "a page deleted while its child pages are changed"
    editor = PEOPLE["editor@example.test"]
    people = [login("editor@example.test") for _ in range(KIN_PEOPLE)]
    children = planted(f"{RUN} kin {number}", KIN, editor, kind="page")
    # Added after the children, so their keys are smaller than the page's.
    top = add(people[0], f"{RUN} kin top {number}", screen="pages")
    doomed = add(people[0], f"{RUN} kin doomed {number}", screen="pages")
    sql(f"update {TABLE} set parent_id = {top} where id = {doomed}")
    sql(f"update {TABLE} set parent_id = {doomed} where title like '{RUN} kin {number} %' and type = 'page'")
    binned, _ = call(people[0], "POST", "/admin/pages/bulk", {"action": "trash", "ids[]": [str(doomed)]})
    expect(scenario, "the page's move to the Trash", binned, 302)
    before = deadlocks()
    answers = []

    def tick(session, action, ticked):
        status, _ = call(session, "POST", "/admin/pages/bulk", {"action": action, "ids[]": [str(entry) for entry in ticked]})
        answers.append((f"{action} of {len(ticked)}", status))

    def one_person(which):
        chance = random.Random(7000 * number + which)
        if which == 0:
            tick(people[which], "delete", [doomed])
        elif which == 1:
            # The page itself, ticked beside children with smaller keys: held after them. It is in the
            # Trash already, so the action leaves it as it is, and holds its row all the same.
            for _ in range(2):
                tick(people[which], "trash", chance.sample(children, KIN_TICKED) + [doomed])
        elif which < 4:
            for action in ("trash", "restore", "trash"):
                tick(people[which], action, chance.sample(children, KIN_TICKED))
        else:
            for child in chance.sample(children, 8):
                # The parent is sent as the form shows it, so the save leaves the page where it is.
                status, _ = call(people[which], "PUT", f"/admin/pages/{child}/edit",
                                 fields(f"{RUN} kin {number} saved {child}", parent=str(doomed)))
                answers.append(("save", status))

    at_once(KIN_PEOPLE, one_person)
    ended = deadlocks() - before
    # A bulk action is answered with a redirect; a save of a page that went to the Trash meanwhile finds
    # no edit screen.
    odd = [(what, status) for what, status in answers if status != 302 and (what != "save" or status != 404)]
    expect(scenario, "the answers that were an error", odd, [])
    expect(scenario, "how many requests were answered", len(answers), 1 + 2 + 2 * 3 + 2 * 8)
    expect(scenario, "the deleted page", row(doomed), None)
    kin = f"title like '{RUN} kin {number} %' and type = 'page'"
    expect(scenario, "child pages left under the deleted page",
           one(f"select count(*) from {TABLE} where {kin} and parent_id = {doomed}"), "0")
    expect(scenario, "child pages under the deleted page's own parent",
           one(f"select count(*) from {TABLE} where {kin} and parent_id = {top}"), str(KIN))
    return ended


def nobody_holds_a_row_by_ticking_it(number):
    """While another session holds the row of an editor's draft, a contributor, who isn't shown that
    draft, ticks it beside a post of their own, saves to it, and asks to delete it. A row is held only
    once it is the person's to act on, so none of the three waits for the held row: all are answered while
    it is still held, and the contributor's own post is moved. (Before, each of them took the row first and
    asked afterwards: the lowest role could keep anyone's rows held. The second review's F1.)

    The contributor then ticks forty posts of their own and nothing else. The rows named are the rows held,
    on every server: MySQL, left to choose its own way to forty of a kind's rows, goes by the index on the
    kind and waits for the held row, which nobody ticked (4.4 s where it now takes 0.06 s)."""
    scenario = "a row that isn't the person's to act on"
    eves, cys = login("editor@example.test"), login("contributor@example.test")
    hidden = add(eves, f"{RUN} hidden {number}")
    own = add(cys, f"{RUN} mine {number}")
    # Held for longer than three requests take on any machine.
    holder = threading.Thread(target=sql, args=(holding(hidden, "select 1", 6),))
    holder.start()
    time.sleep(HEAD_START)
    started = time.monotonic()
    answers = [
        call(cys, "POST", "/admin/posts/bulk", {"action": "trash", "ids[]": [str(hidden), str(own)]}),
        call(cys, "PUT", f"/admin/posts/{hidden}/edit", fields("Taken")),
        call(cys, "POST", "/admin/posts/bulk", {"action": "delete", "ids[]": [str(hidden)]}),
    ]
    many = planted(f"{RUN} many {number}", 40, CY)
    answers.append(call(cys, "POST", "/admin/posts/bulk", {"action": "trash", "ids[]": [str(entry) for entry in many]}))
    waited = time.monotonic() - started
    still_held = holder.is_alive()
    holder.join()
    expect(scenario, "the answers", [status for status, _ in answers], [302, 404, 302, 302])
    expect(scenario, f"all four were answered while the row was still held ({waited:.2f}s)", still_held, True)
    in_the_trash = sql(f"select count(*) from {TABLE} where title like '{RUN} many {number} %' and status = 'trash'")
    expect(scenario, "the contributor's forty posts, moved to the Trash", in_the_trash, ["40"])
    expect(scenario, "the contributor's own post", row(own), (f"{RUN} mine {number}", "trash", 0))
    expect(scenario, "the editor's draft", row(hidden), (f"{RUN} hidden {number}", "draft", 0))
    # The control: the editor, whose row it is to act on, does wait for it.
    answer = while_held(hidden, "select 1", lambda: call(eves, "POST", "/admin/posts/bulk",
                                                         {"action": "trash", "ids[]": [str(hidden)]}))
    expect(scenario, "the editor's own action, which waited", (answer[0], row(hidden)[1]), (302, "trash"))


def lines_for(entry, said="an entry was changed"):
    if LOG is None:
        return None
    with open(LOG, encoding="utf-8", errors="replace") as log:
        return sum(1 for line in log if said in line and f"entry={entry} " in line + " ")


ADDED = "an entry was added"
MOVED = "moved to the Trash, restored or deleted"


def cut_change(scenario, session, entry, kind, title, after, settle):
    """Sends one change to `entry` (a save, a bulk action, or the add of a new entry called `title`),
    hangs up `after` seconds in, and checks that the change and its line went together. Returns whether
    the change was made."""
    if kind == "a save":
        before = lines_for(entry)
        hang_up(session, "PUT", f"/admin/posts/{entry}/edit", fields(title), after=after)
        time.sleep(settle)
        changed, logged = row(entry)[0] == title, lines_for(entry)
    elif kind == "a bulk action":
        was, before = row(entry)[1], lines_for(entry, MOVED)
        action = "restore" if was == "trash" else "trash"
        hang_up(session, "POST", "/admin/posts/bulk", {"action": action, "ids[]": [str(entry)]}, after=after)
        time.sleep(settle)
        changed, logged = row(entry)[1] != was, lines_for(entry, MOVED)
    else:
        before = 0
        hang_up(session, "POST", "/admin/posts", fields(title), after=after)
        time.sleep(settle)
        added = sql(f"select id from {TABLE} where title = '{title}'")
        changed, logged = bool(added), lines_for(added[0], ADDED) if added else 0
    if before is not None:
        expect(scenario, f"lines logged for {kind} cut after {after * 1000:.0f} ms that "
                         f"{'was' if changed else 'was not'} made", logged - before, int(changed))
    return int(changed)


def a_client_that_hangs_up(number):
    """A client sends a save, an add or a bulk action and leaves a moment later. Wherever the handler
    was when it left, the change was made and logged, or neither."""
    scenario = "a change whose client hangs up"
    eves = login("editor@example.test")
    entry = add(eves, f"{RUN} cut {number}")
    made = 0
    for cut in range(12):
        kind = ("a save", "an add", "a bulk action")[cut % 3]
        title = f"{RUN} cut {number} take {cut}"
        if kind == "a bulk action":
            # Its own entry, so that the save's entry is never in the Trash when a save is sent.
            title = f"{RUN} cut {number}"
        made += cut_change(scenario, eves, entry if kind == "a save" else binned(eves, number), kind, title,
                           0.001 * (cut * 3), 0.5)
    return made


def binned(session, number):
    """The entry the bulk actions of round `number` are cut on, made when it is first asked for."""
    title = f"{RUN} bin {number}"
    found = sql(f"select id from {TABLE} where title = '{title}'")
    return int(found[0]) if found else add(session, title)


def slow_commits():
    """Makes every commit half a second long for as long as it is held open, and returns what puts that
    back. PostgreSQL: a trigger that waits when the transaction ends. MySQL: the wait its log takes
    before it is written. MariaDB has neither as it is started here, so there is nothing to return."""
    if POSTGRES:
        sql("create or replace function content_e2e_slow() returns trigger language plpgsql as "
            "$$ begin perform pg_sleep(0.5); return null; end $$")
        sql(f"create constraint trigger content_e2e_slow_commit after insert or update on {TABLE} "
            "deferrable initially deferred for each row execute function content_e2e_slow()")
        return lambda: (sql(f"drop trigger if exists content_e2e_slow_commit on {TABLE}"),
                        sql("drop function if exists content_e2e_slow()"))
    if "MariaDB" in one("select version()") or one("select @@log_bin") != "1":
        return None
    sql("set global binlog_group_commit_sync_delay = 500000")
    return lambda: sql("set global binlog_group_commit_sync_delay = 0")


def a_client_that_hangs_up_inside_the_commit(number):
    """The one moment a cut could part a change from its line: the change is written, its commit is on its
    way, and the client leaves. The commit is made slow for this round so that the cut lands inside it."""
    scenario = "a change whose client hangs up while it commits"
    if LOG is None:
        return 0
    eves = login("editor@example.test")
    entry = add(eves, f"{RUN} slow {number}")
    other = add(eves, f"{RUN} slow bin {number}")
    put_back = slow_commits()
    if put_back is None:
        return 0
    made = 0
    try:
        for cut, kind in enumerate(("a save", "an add", "a bulk action")):
            title = f"{RUN} slow {number} take {cut}"
            made += cut_change(scenario, eves, other if kind == "a bulk action" else entry, kind, title,
                               0.2 + 0.05 * cut, 1.5)
    finally:
        put_back()
    if made < 3:
        wrong.append(f"{scenario}: {made} of the three cut changes were made, so the round shows too little")
    return made


SCENARIOS = [
    bulk_actions_over_the_same_entries_at_once,
    a_page_deleted_while_its_child_pages_are_changed,
    nobody_holds_a_row_by_ticking_it,
    published_while_a_save_waits,
    changed_while_a_form_was_open,
    standing_lost_while_a_save_waits,
    many_adds_of_one_title,
    pages_moved_under_each_other,
    a_move_waits_for_the_line_above_its_parent_and_for_no_other_page,
    a_change_the_database_ends_is_tried_again,
    a_client_that_hangs_up,
    a_client_that_hangs_up_inside_the_commit,
]
if ONLY is not None:
    unknown = ONLY - {scenario.__name__ for scenario in SCENARIOS}
    if unknown:
        sys.exit(f"No scenario is called {', '.join(sorted(unknown))}.")
# What each scenario hands back, added up over the rounds: the slowest bulk action, the moves made of
# those sent at once, the cut changes that were made, and those cut inside a commit.
told = {scenario.__name__: [] for scenario in SCENARIOS}
ran = 0
ended_before = deadlocks()
for number in range(ROUNDS):
    for scenario in SCENARIOS:
        if ONLY is None or scenario.__name__ in ONLY:
            told[scenario.__name__].append(scenario(number) or 0)
            ran += 1
slowest_bulk = max(told["bulk_actions_over_the_same_entries_at_once"], default=0.0)
moved_at_once = sum(told["pages_moved_under_each_other"])
move_rounds = len(told["pages_moved_under_each_other"])
cut_and_made = sum(told["a_client_that_hangs_up"])
cut_in_commit = sum(told["a_client_that_hangs_up_inside_the_commit"])
ended_for_kin = sum(told["a_page_deleted_while_its_child_pages_are_changed"])
kin_rounds = len(told["a_page_deleted_while_its_child_pages_are_changed"])
ended_in_all = deadlocks() - ended_before

# The rows this run made are taken away again: nothing else is touched.
sql(f"delete from {TABLE} where title like '{RUN} %'")

bulk_rounds = len(told["bulk_actions_over_the_same_entries_at_once"])
print(f"{ROUNDS} rounds of {ran // ROUNDS if ROUNDS else 0} scenarios; {bulk_rounds * PILE_PEOPLE * PILE_ACTIONS} bulk actions sent eight at a time over the same "
      f"entries, the slowest answered in {slowest_bulk:.2f}s; {move_rounds * MOVES_AT_ONCE * 2} sets of pages "
      f"moved under each other at once, {moved_at_once} of the moves made and no page left above itself; {cut_and_made} of {len(told['a_client_that_hangs_up']) * 12} cut changes were made, and "
      f"{cut_in_commit} of those cut inside a commit; {kin_rounds} pages with {KIN} child pages deleted while "
      f"their children were changed, the server ending {ended_for_kin} transactions that were then run again; "
      f"{ended_in_all} transactions ended by the server in the whole run"
      + ("" if LOG else "; no log named, so no line was looked for"))
if wrong:
    print(f"{len(wrong)} wrong:")
    for line in wrong:
        print("  " + line)
    sys.exit(1)
print("Every round ended right.")
