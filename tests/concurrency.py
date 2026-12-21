"""Two requests at the same moment, and a client that hangs up, on a database server.

A change to an entry holds the entry's row and reads again, behind that lock, who is asking and what
the entry is. Nothing but real requests on a real server shows that working, so this sends them. In
most rounds a second database session holds the entry's row first, the request arrives and waits for
it, the session changes something and lets go, and the request then has to find the change.

    python3 tests/concurrency.py <site url> '<command that runs SQL>' [rounds]

It runs against the application `e2e/serve.sh` starts, with the test accounts' password in
`E2E_PASSWORD`, and exits 1 if any round ends wrong. `./test-all.sh` runs it on PostgreSQL, MySQL
and MariaDB. With `CONTENT_E2E_LOG` naming the file the application's log is written to, the last
scenario also looks for the line each change leaves.

Every row it reads or changes is one it made in this run, found by the title or the id it gave it.
"""
import http.cookiejar
import json
import os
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
PASSWORD = os.environ.get("E2E_PASSWORD", "")
if not PASSWORD:
    sys.exit("Set E2E_PASSWORD to the password e2e/serve.sh gave the test accounts.")
LOG = os.environ.get("CONTENT_E2E_LOG")
# What this run's titles start with, so that it reads and counts only rows of its own.
RUN = "c" + uuid.uuid4().hex[:8]
TABLE = "otw_content_entries"
# How long a holder keeps an entry's row, and how long after it took the row the request is sent.
HELD, HEAD_START = 1.6, 0.5


def sql(statement):
    done = subprocess.run(SQL + [statement], capture_output=True, text=True, check=True)
    return [line for line in done.stdout.splitlines() if line.strip()]


def one(statement):
    return sql(statement)[0].strip()


POSTGRES = "PostgreSQL" in one("select version()")


def holding(entry, change):
    """One statement that takes the entry's row, waits, makes `change` and lets go."""
    if POSTGRES:
        return (f"begin; select id from {TABLE} where id = {entry} for update; select pg_sleep({HELD}); "
                f"{change}; commit;")
    return (f"start transaction; select id from {TABLE} where id = {entry} for update; do sleep({HELD}); "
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
    publish = f"update {TABLE} set status = 'publish' where id = {entry}"

    answer = while_held(entry, publish, lambda: call(cys, "PUT", f"/admin/posts/{entry}/edit", fields("Changed live")))
    expect(scenario, "the save's answer", answer[0], 403)
    expect(scenario, "the entry", row(entry), (title, "publish", 0))

    sql(f"update {TABLE} set status = 'draft' where id = {entry}")
    trash = {"action": "trash", "ids[]": [str(entry)]}
    answer = while_held(entry, publish, lambda: call(cys, "POST", "/admin/posts/bulk", trash))
    expect(scenario, "the bulk action's answer", answer[0], 403)
    expect(scenario, "the entry after the bulk action", row(entry), (title, "publish", 0))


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


def many_adds_of_one_title(number):
    """Twelve posts with one title, added at the same moment. Each one that is added has a slug of its own;
    one that lost its slug to another in the same instant is told so and adds nothing; none fails."""
    scenario = "twelve posts of one title at once"
    eves = login("editor@example.test")
    title = f"{RUN} same {number}"
    answers = []
    gate = threading.Barrier(12)

    def send():
        gate.wait()
        answers.append(call(eves, "POST", "/admin/posts", fields(title)))

    threads = [threading.Thread(target=send) for _ in range(12)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    added = sum(1 for status, location in answers if status == 302 and location.endswith("/admin/posts"))
    told = sum(1 for status, location in answers if status == 302 and location.endswith("/admin/posts/new"))
    slugs = sql(f"select slug from {TABLE} where title = '{title}'")
    expect(scenario, "every answer is an add or a message", added + told, 12)
    expect(scenario, "the rows are the adds that were answered", len(slugs), added)
    expect(scenario, "no two share a slug", len(set(slugs)), len(slugs))
    if added == 0:
        wrong.append(f"{scenario}: not one of the twelve was added")


def two_pages_each_under_the_other(number):
    """Two pages, each moved under the other at the same moment. One move may win, or neither: never both,
    which would leave each page its own ancestor."""
    scenario = "two pages each moved under the other"
    eves = login("editor@example.test")
    first = add(eves, f"{RUN} page a{number}", "publish", "pages")
    second = add(eves, f"{RUN} page b{number}", "publish", "pages")
    gate = threading.Barrier(2)

    def move(page, title, under):
        gate.wait()
        call(eves, "PUT", f"/admin/pages/{page}/edit", fields(title, "publish", parent=str(under)))

    threads = [threading.Thread(target=move, args=(first, f"{RUN} page a{number}", second)),
               threading.Thread(target=move, args=(second, f"{RUN} page b{number}", first))]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    parents = (row(first)[2], row(second)[2])
    if parents == (second, first):
        wrong.append(f"{scenario}: each page is now under the other")
    return parents != (0, 0)


def lines_for(entry):
    if LOG is None:
        return None
    with open(LOG, encoding="utf-8", errors="replace") as log:
        return sum(1 for line in log if "an entry was changed" in line and f"entry={entry} " in line + " ")


def a_client_that_hangs_up(number):
    """A client sends a save and leaves a moment later. Wherever the handler was when it left, the entry
    was changed and the change logged, or neither."""
    scenario = "a save whose client hangs up"
    eves = login("editor@example.test")
    entry = add(eves, f"{RUN} cut {number}")
    made = 0
    for cut in range(12):
        title = f"{RUN} cut {number} take {cut}"
        before = lines_for(entry)
        hang_up(eves, "PUT", f"/admin/posts/{entry}/edit", fields(title), after=0.001 * (cut * 3))
        time.sleep(0.5)
        changed = row(entry)[0] == title
        made += changed
        after = lines_for(entry)
        if before is not None:
            expect(scenario, f"lines logged for a save cut after {cut * 3} ms that {'was' if changed else 'was not'} made",
                   after - before, int(changed))
    return made


def a_client_that_hangs_up_inside_the_commit(number):
    """The one moment a cut could part a change from its line: the change is written, its commit is on its
    way, and the client leaves. The commit is made slow for this round, by a trigger that only this
    database has, so that the cut lands inside it. On PostgreSQL only, which has such triggers."""
    scenario = "a save whose client hangs up while it commits"
    if not POSTGRES or LOG is None:
        return 0
    eves = login("editor@example.test")
    entry = add(eves, f"{RUN} slow {number}")
    sql("create or replace function content_e2e_slow() returns trigger language plpgsql as "
        "$$ begin perform pg_sleep(0.5); return null; end $$")
    sql(f"create constraint trigger content_e2e_slow_commit after update on {TABLE} "
        "deferrable initially deferred for each row execute function content_e2e_slow()")
    made = 0
    try:
        for cut in range(3):
            title = f"{RUN} slow {number} take {cut}"
            before = lines_for(entry)
            hang_up(eves, "PUT", f"/admin/posts/{entry}/edit", fields(title), after=0.2 + 0.08 * cut)
            time.sleep(1.5)
            changed = row(entry)[0] == title
            made += changed
            expect(scenario, f"lines logged for a save cut {200 + 80 * cut} ms in that "
                             f"{'was' if changed else 'was not'} made", lines_for(entry) - before, int(changed))
    finally:
        sql(f"drop trigger if exists content_e2e_slow_commit on {TABLE}")
        sql("drop function if exists content_e2e_slow()")
    if made == 0:
        wrong.append(f"{scenario}: no cut save was made, so the round shows nothing")
    return made


moved = 0
cut_and_made = 0
for number in range(ROUNDS):
    published_while_a_save_waits(number)
    changed_while_a_form_was_open(number)
    standing_lost_while_a_save_waits(number)
    many_adds_of_one_title(number)
    moved += two_pages_each_under_the_other(number)
    cut_and_made += a_client_that_hangs_up(number)
    a_client_that_hangs_up_inside_the_commit(number)

# The rows this run made are taken away again: nothing else is touched.
sql(f"delete from {TABLE} where title like '{RUN} %'")

if moved == 0:
    wrong.append("two pages each moved under the other: no move was ever made, so the round shows nothing")
print(f"{ROUNDS} rounds of {7 if POSTGRES and LOG else 6} scenarios; {moved} rounds in which a page moved; "
      f"{cut_and_made} of {ROUNDS * 12} cut saves were made"
      + ("" if LOG else "; no log named, so no line was looked for"))
if wrong:
    print(f"{len(wrong)} wrong:")
    for line in wrong:
        print("  " + line)
    sys.exit(1)
print("Every round ended right.")
