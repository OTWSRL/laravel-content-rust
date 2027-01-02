"""Requests at the same moment, and a client that hangs up, on a database server.

A change to an entry holds the entry's row and reads again, behind that lock, who is asking and what
the entry is. Nothing but real requests on a real server shows that working, so this sends them. In
most rounds a second database session holds the entry's row first, the request arrives and waits for
it, the session changes something and lets go, and the request then has to find the change.

The second session says when it holds the row, and the request is sent after that: nothing here is
given a head start by the clock. (It once was, half a second, and on a busy machine the session had
not taken the row yet when the request went: the check failed by its own clock, on the machine a
release is made from.)

    python3 tests/concurrency.py <site url> '<command that runs SQL>' [rounds] [scenarios]

`scenarios` names the ones to run, by their functions' names with commas between: every one when it is
left out, which is how `./test-all.sh` runs it.

It runs against the application `e2e/serve.sh` starts, with the test accounts' password in
`E2E_PASSWORD`, and exits 1 if any round ends wrong. `./test-all.sh` runs it on PostgreSQL, MySQL
and MariaDB. With `CONTENT_E2E_LOG` naming the file the application's log is written to, the scenario of the
client that hangs up also looks for the line each change leaves. With `CONTENT_E2E_PID` naming the application's
process, the run ends by telling it to stop while a change is on its way: it doesn't run any more after that.

Every row it reads or changes is one it made in this run, found by the title or the id it gave it.
"""
import concurrent.futures
import hashlib
import http.cookiejar
import itertools
import json
import os
import queue
import random
import re
import shlex
import signal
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
# The application's own process: named, it is told to stop at the end of the run, and what is on its way then
# is looked for.
SITE = int(os.environ["CONTENT_E2E_PID"]) if os.environ.get("CONTENT_E2E_PID") else None
# How long the application waits for its work when it is told to stop, in seconds, as e2e/serve.sh sets it.
STOP_WAITS = 4
# What this run's titles start with, so that it reads and counts only rows of its own.
RUN = "c" + uuid.uuid4().hex[:8]
TABLE = "content_entries"
# How long a row stays held once the request that is to wait for it has been sent. It is no head
# start: what shows that a request waited is that its answer came after the row was let go.
HELD = 1.6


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


def a_session():
    """The command for a database session that stays open and takes statements as they are sent: the
    command that runs one statement, without its last word, with its input left open."""
    command = list(SQL)
    if command[-1] not in ("-c", "-e") or "exec" not in command:
        sys.exit("The command that runs SQL is `docker exec <container> <client> ... -c` (or `-e`): "
                 "a session of its own is started from it.")
    command.pop()
    command.insert(command.index("exec") + 1, "-i")
    # MySQL's and MariaDB's clients keep their answers back until they end unless told otherwise.
    return command + ([] if POSTGRES else ["-n"])


class Holder:
    """A database session of its own, in a transaction, that takes rows and says when it has them.

    Each statement is followed by one that says a mark, and the session is read until the mark comes
    back: so whoever asked knows the statement has run, and a row asked for is a row held, however
    busy the machine is."""

    def __init__(self):
        self.session = subprocess.Popen(a_session(), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.STDOUT, text=True, bufsize=1)
        self.said = queue.Queue()
        self.marks = 0
        self.failed = False
        threading.Thread(target=self._read, daemon=True).start()
        self.run("begin" if POSTGRES else "start transaction")

    def _read(self):
        for line in self.session.stdout:
            self.said.put(line.strip())
        self.said.put(None)

    def send(self, statement):
        """Sends a statement without waiting for it, and returns the mark that follows it."""
        self.marks += 1
        mark = f"{RUN}-mark-{self.marks}"
        self.session.stdin.write(f"{statement};\nselect '{mark}';\n")
        self.session.stdin.flush()
        return mark

    def answer(self, mark, wait=60):
        """What the session said up to `mark`. `failed` is set when the server refused the statement,
        as it does to break a deadlock."""
        lines, until = [], time.monotonic() + wait
        while True:
            try:
                line = self.said.get(timeout=max(0.01, until - time.monotonic()))
            except queue.Empty:
                raise AssertionError(f"a database session did not answer in {wait}s: {lines[-3:]}") from None
            if line is None or line.startswith("ERROR"):
                self.failed = True
                return lines + [line or "the session ended"]
            if line == mark:
                return lines
            lines.append(line)

    def run(self, statement):
        return self.answer(self.send(statement))

    def take(self, entry, table=TABLE):
        """Holds the row of `entry`, or that of `table` with this key, and returns once it is held."""
        held = self.run(f"select id from {table} where id = {entry} for update")
        assert not self.failed and held == [str(entry)], f"the session did not take the row of {entry}: {held}"
        return self

    def let_go(self, change="select 1"):
        """Makes `change`, keeps it, and ends the session."""
        self.run(change)
        self.run("commit")
        self.close()

    def close(self):
        try:
            self.session.stdin.close()
        except OSError:
            pass
        self.session.wait(timeout=30)


def waiting_for_a_lock():
    """How many of the server's sessions are waiting for a lock now, by its own account."""
    if POSTGRES:
        return int(one("select count(*) from pg_stat_activity "
                       "where datname = current_database() and wait_event_type = 'Lock'"))
    # MySQL and MariaDB answer this from a copy, made anew only when nobody has asked for a tenth of a second. Asked
    # more often, as on a quick machine, they say what they said first for as long as they are asked.
    time.sleep(0.15)
    return int(one("select count(*) from information_schema.innodb_trx where trx_state = 'LOCK WAIT'"))


def once_one_waits(wait=30):
    """Returns once a session of the server's is waiting for a lock."""
    until = time.monotonic() + wait
    while waiting_for_a_lock() == 0:
        assert time.monotonic() < until, f"no session came to wait for a lock in {wait}s"
        time.sleep(0.05)


def answered_while(holder, send, wait=30):
    """Sends `send()` while `holder` holds its rows, and returns its answer and whether it came while
    they were still held. A request that waits for one of those rows is let through after `wait`
    seconds by letting them go, and is then said to have waited."""
    box = {}
    sender = threading.Thread(target=lambda: box.update(answer=send()))
    sender.start()
    sender.join(wait)
    unheld = not sender.is_alive()
    holder.let_go()
    sender.join()
    return box["answer"], unheld


def answered_after(holder, send, change="select 1"):
    """Sends `send()` while `holder` holds its rows, lets them go after a while with `change` made,
    and returns the answer and whether it came only after that."""
    box = {}

    def sent():
        box["answer"] = send()
        box["at"] = time.monotonic()

    sender = threading.Thread(target=sent)
    sender.start()
    time.sleep(HELD)
    let_go_at = time.monotonic()
    holder.let_go(change)
    sender.join()
    return box["answer"], box["at"] >= let_go_at


def client():
    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, *args, **kwargs):
            return None

    jar = http.cookiejar.CookieJar()
    session = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar), NoRedirect)
    session.jar = jar
    return session


def call(session, method, path, form=None, accept=None):
    """The status of the answer, and where it sends the browser, or what a program is told that asks for JSON."""
    data = urllib.parse.urlencode(form, doseq=True).encode() if form is not None else None
    request = urllib.request.Request(BASE + path, data=data, method=method)
    if accept is not None:
        request.add_header("Accept", accept)
    request.add_header("Sec-Fetch-Site", "same-origin")
    request.add_header("Origin", BASE)
    try:
        answer = session.open(request)
        return answer.status, answer.headers.get("Location", "")
    except urllib.error.HTTPError as error:
        if accept == "application/json":
            return error.code, json.loads(error.read())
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


def is_added(status, location, screen="posts"):
    """Whether an answer leads into the form of an entry that was added."""
    return status == 302 and re.search(rf"/admin/{screen}/\d+/edit$", location) is not None


def add(session, title, status="draft", screen="posts", **more):
    """Adds an entry and returns its key: the one that the answer leads to, since entries of two types may have one title."""
    status_code, location = call(session, "POST", f"/admin/{screen}", fields(title, status, **more))
    if not is_added(status_code, location, screen):
        said = inertia(session, urllib.parse.urlsplit(location).path)["errors"] if status_code == 302 else None
        raise AssertionError(f"{title} was not added: {status_code} {location} {said}")
    return int(location.split("/")[-2])


def row(entry):
    """The entry's title, status and parent, as the table has them now."""
    found = sql(f"select concat(title, '|', status, '|', coalesce(parent_id, 0)) from {TABLE} where id = {entry}")
    if not found:
        return None
    title, status, parent = found[0].rsplit("|", 2)
    return title, status, int(parent)


def while_held(entry, change, request):
    """Holds the entry's row in a session of its own, sends `request` once it is held, has the session
    make `change` and let go, and returns what the request was answered."""
    answer, waited = answered_after(Holder().take(entry), request, change)
    # The request was sent while the row was held. If it was answered before the row was let go, it
    # never asked for the row, and the round would prove nothing.
    assert waited, "the request did not wait for the entry's row: it was answered while the row was held"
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


def a_body_cleaned_while_a_save_waits(number):
    """An author's own published post holds a script that an editor once saved into it. A formatted text
    sent back exactly as it is stored is passed on as it is, whoever sends it, and the admin decides
    that when the request arrives. Here the author's save of that body waits for the entry's row while
    the body is cleaned: the save is refused as out of date, and the script is not stored again by
    someone who may write none. (Without that look at the row it is stored again in 13 to 17 of 20 tries a server.)

    The control: with nothing changing, the same save keeps the body as it is stored."""
    scenario = "a body cleaned while its author's save waits"
    arts = login("author@example.test")
    title = f"{RUN} script {number}"
    entry = add(arts, title, "publish")
    script, clean = "<p>Kept</p><script>run()</script>", "<p>Kept</p>"
    sql(f"update {TABLE} set body = '{script}' where id = {entry}")
    body = lambda: one(f"select body from {TABLE} where id = {entry}")
    save = lambda: call(arts, "PUT", f"/admin/posts/{entry}/edit", fields(title, "publish", body=script))
    expect(scenario, "the save of the body as it is stored", (save()[0], body()), (302, script))
    answer, waited = answered_after(Holder().take(entry), save, f"update {TABLE} set body = '{clean}' where id = {entry}")
    expect(scenario, "the save waited for the entry's row", waited, True)
    expect(scenario, "the save's answer", answer[0], 302)
    expect(scenario, "the body after the save that waited", body(), clean)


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


def a_session_that_ends_while_a_change_waits(number):
    """While a contributor's change waits for the entry, or for their account, their session's row goes, as it does when they
    sign out. The change is refused and nothing of it is there, whichever it is."""
    scenario = "a change whose session ended while it waited"

    def saved(cys, entry):
        return call(cys, "PUT", f"/admin/posts/{entry}/edit", fields("Saved all the same"))

    def trashed(cys, entry):
        return call(cys, "POST", "/admin/posts/bulk", {"action": "trash", "ids[]": [str(entry)]})

    def brought_back(cys, entry):
        """The first version there was, with what the compare screen sends with its button."""
        earlier = f"/admin/posts/{entry}/revisions/{one(f'select min(id) from content_revisions where entry_id = {entry}')}"
        words = urllib.request.Request(BASE + earlier, headers={"Accept": "application/json"})
        shown = {"seen": inertia(cys, f"/admin/posts/{entry}/revisions")["options"]["seen"],
                 "mark": json.loads(cys.open(words).read().decode())["mark"]}
        return lambda: call(cys, "POST", f"{earlier}/restore", shown)

    for what, held, change in [
        ("a save", TABLE, lambda *it: lambda: saved(*it)),
        ("a bulk action", TABLE, lambda *it: lambda: trashed(*it)),
        ("bringing a version back", TABLE, brought_back),
        ("an autosave", "accounts", lambda *it: lambda: typed(*it, "Typed all the same")),
    ]:
        cys = login("contributor@example.test")
        title = f"{RUN} signed out of {what} {number}"
        entry = add(cys, title)
        call(cys, "PUT", f"/admin/posts/{entry}/edit", fields(f"{title} b"))
        before, send = (row(entry), versions(entry), autosaves(entry)), change(cys, entry)
        holder = Holder().take(CY if held == "accounts" else entry, held)
        (status, _), waited = answered_after(holder, send, f"delete from sessions where user_id = {CY}")
        expect(scenario, f"the answer to {what}, and that it waited", (status, waited), (403, True))
        expect(scenario, f"what is there after {what}", (row(entry), versions(entry), autosaves(entry)), before)


def typed(session, entry, title, body="", excerpt="", screen="posts"):
    """Keeps what is typed into an entry's form, as its page does once a minute: the status, and the answer."""
    form = {"values[title]": title, "values[body]": body, "values[excerpt]": excerpt}
    data = urllib.parse.urlencode(form).encode()
    request = urllib.request.Request(f"{BASE}/admin/{screen}/{entry}/autosave", data=data, method="POST")
    for name, value in (("Accept", "application/json"), ("Sec-Fetch-Site", "same-origin"), ("Origin", BASE)):
        request.add_header(name, value)
    try:
        answer = session.open(request)
        return answer.status, json.loads(answer.read().decode())
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode()


def autosaves(entry):
    """What is kept beside the entry: whose it is, and its title."""
    return sql(f"select concat(user_id, '|', title) from content_autosaves where entry_id = {entry} order by user_id")


def versions(entry):
    """The titles of the entry's earlier versions, the oldest first."""
    return sql(f"select title from content_revisions where entry_id = {entry} order by id")


def an_autosave_beside_a_change_of_its_entry(number):
    """While a contributor's draft is being published, scheduled, trashed or given to somebody else, by a change that
    holds its row, what the contributor types is kept at once: it waits for no change of the entry, and no change waits
    for it. It is judged by what the entry is until then. From then on the contributor's next one is refused, what is
    kept is shown to nobody, and nothing of the entry has changed by it."""
    scenario = "an autosave beside a change of its entry"
    cys = login("contributor@example.test")
    title = f"{RUN} typed {number}"
    entry = add(cys, title)
    # A row that is there already: the first one asks the entry's row whether there is an entry.
    expect(scenario, "the first autosave", typed(cys, entry, "Typed")[0], 200)
    before = (f"status = 'draft', public_slug = null, trashed_status = null, author_id = {CY}, "
              f"published_at = '2026-12-01 00:00:00'")
    for what, change, wanted in [
        ("published", "status = 'publish', public_slug = slug", 403),
        ("scheduled", "status = 'publish', public_slug = slug, published_at = '2199-01-01 00:00:00'", 403),
        ("in the Trash", "status = 'trash', trashed_status = 'draft'", 404),
        ("somebody else's", f"author_id = {PEOPLE['editor@example.test']}", 404),
    ]:
        holder = Holder().take(entry)
        holder.run(f"update {TABLE} set {change} where id = {entry}")
        (status, _), unheld = answered_while(holder, lambda: typed(cys, entry, f"Typed while it is made {what}"))
        expect(scenario, f"the autosave while the entry is made {what}, and that it didn't wait",
               (status, unheld), (200, True))
        said = [typed(cys, entry, "Typed too late")[0], opens(cys, f"/admin/posts/{entry}/revisions/autosave")]
        expect(scenario, f"the next one, and a look at the one before, of an entry that is {what}", said, [wanted] * 2)
        expect(scenario, f"what is kept of an entry that is {what}", autosaves(entry),
               [f"{CY}|Typed while it is made {what}"])
        expect(scenario, f"the title of an entry that is {what}", row(entry)[0], title)
        sql(f"update {TABLE} set {before} where id = {entry}")

    # Deleted for good in the same moment, with something kept beside it and without: there is no such entry, nothing
    # is made, and nothing is left.
    for kept in (True, False):
        other = add(cys, f"{title} to go {kept}")
        if kept:
            expect(scenario, "the first autosave of it", typed(cys, other, "Typed")[0], 200)
        holder = Holder().take(other)
        holder.run(f"delete from {TABLE} where id = {other}")
        (status, _), waited = answered_after(holder, lambda: typed(cys, other, "Typed too late"))
        expect(scenario, "the autosave of an entry that is being deleted", (status, waited), (404, True))
        expect(scenario, "what is left of an entry that was deleted", (autosaves(other), row(other)), ([], None))


def standing_lost_while_an_autosave_waits(number):
    """What a person types waits for their own account, which is being changed: their role goes, or their password is
    set anew. It is refused, and nothing is kept."""
    scenario = "an autosave of someone who lost their standing while it waited"
    cys = login("contributor@example.test")
    title = f"{RUN} typed by one who may not {number}"
    entry = add(cys, title)
    role_id, model_type = one(f"select concat(role_id, '|', model_type) from model_has_roles "
                              f"where model_id = {CY}").split("|", 1)
    keep = lambda: typed(cys, entry, "Typed too late")
    for what, change, back in [
        ("without their role", f"delete from model_has_roles where model_id = {CY}",
         f"insert into model_has_roles (role_id, model_type, model_id) values ({role_id}, '{model_type}', {CY})"),
        ("with another password", f"update accounts set password = 'set-anew-by-a-manager' where id = {CY}",
         f"update accounts set password = '{HASH}' where id = {CY}"),
    ]:
        try:
            (status, _), waited = answered_after(Holder().take(CY, "accounts"), keep, change)
        finally:
            sql(back)
        expect(scenario, f"the autosave of someone {what}, and that it waited", (status, waited), (403, True))
        expect(scenario, f"what is kept for someone {what}", autosaves(entry), [])
        cys = login("contributor@example.test")
    # What the entry is by then is asked behind that wait, too.
    before = f"status = 'draft', public_slug = null, trashed_status = null, author_id = {CY}"
    for what, change, wanted in [
        ("published", "status = 'publish', public_slug = slug", 403),
        ("in the Trash", "status = 'trash', trashed_status = 'draft'", 404),
        ("somebody else's", f"author_id = {PEOPLE['editor@example.test']}", 404),
    ]:
        (status, _), waited = answered_after(Holder().take(CY, "accounts"), keep,
                                             f"update {TABLE} set {change} where id = {entry}")
        expect(scenario, f"the autosave of an entry that is {what} by then", (status, waited), (wanted, True))
        expect(scenario, f"what is kept of an entry that is {what} by then", autosaves(entry), [])
        sql(f"update {TABLE} set {before} where id = {entry}")
    # And so is the text it holds: one that an editor wrote, with a script, comes back from its author's page as it is
    # stored. Cleaned meanwhile, it isn't kept for somebody who may write none.
    script = "<p>Kept</p><script>run()</script>"
    sql(f"update {TABLE} set body = '{script}' where id = {entry}")
    (status, _), waited = answered_after(Holder().take(CY, "accounts"), lambda: typed(cys, entry, "Typed", script),
                                         f"update {TABLE} set body = '<p>Kept</p>' where id = {entry}")
    expect(scenario, "the autosave of a script that was taken out", (status, waited, autosaves(entry)), (409, True, []))
    (status, answer), waited = answered_after(Holder().take(CY, "accounts"), keep)
    expect(scenario, "the autosave with nothing in its way", (status, waited, "mark" in answer), (200, True, True))


def a_writer_deleted_while_their_autosave_waits(number):
    """The account goes while what it typed waits for it: nothing is kept under a key that is nobody's."""
    scenario = "a writer deleted while their autosave waits"
    title = f"{RUN} of one who goes {number}"
    entry = add(login("editor@example.test"), title)
    email = f"{RUN}-{number}@example.test"
    columns = "name, email, password, staff"
    sql(f"insert into accounts ({columns}) select 'Gone', '{email}', password, staff from accounts where id = {CY}")
    gone = int(one(f"select id from accounts where email = '{email}'"))
    sql(f"insert into model_has_roles (role_id, model_type, model_id) select role_id, model_type, {gone} "
        f"from model_has_roles where model_id = {PEOPLE['editor@example.test']}")
    session = login(email)
    expect(scenario, "the first autosave", (typed(session, entry, "Typed")[0], len(autosaves(entry))), (200, 1))
    holder = Holder()
    holder.run(f"delete from accounts where id = {gone}")
    # What the deletion takes with it, as the package's own listener does inside it.
    holder.run(f"delete from content_autosaves where user_id = {gone}")
    (status, _), waited = answered_after(holder, lambda: typed(session, entry, "Typed too late"))
    expect(scenario, "the autosave waited for the account, and its answer", (waited, status), (True, 403))
    expect(scenario, "what is kept", autosaves(entry), [])
    sql(f"delete from model_has_roles where model_id = {gone}")


def an_autosave_passes_nobody_who_waits(number):
    """Somebody waits to change an account whose row is held. An autosave of that person's that comes then stands in
    line behind the change. Held with others, the row would be the autosave's at once on PostgreSQL, and the next one's
    after it: whoever waits to hold it alone would wait for as long as somebody types."""
    scenario = "an autosave beside a change that waits for the account"
    cys = login("contributor@example.test")
    entry = add(cys, f"{RUN} in line {number}")
    first, change = Holder(), Holder()
    held = first.run(f"select id from accounts where id = {CY} {'lock in share mode' if MARIADB else 'for share'}")
    assert held == [str(CY)], f"the session did not take the row of {CY}: {held}"
    changed = change.send(f"update accounts set name = name where id = {CY}")
    once_one_waits()
    with concurrent.futures.ThreadPoolExecutor(1) as pool:
        autosave = pool.submit(typed, cys, entry, "Typed")
        concurrent.futures.wait([autosave], timeout=2)
        expect(scenario, "whether the autosave went first", autosave.done(), False)
        first.let_go()
        change.answer(changed)
        change.let_go()
        expect(scenario, "its answer, and what is kept", (autosave.result()[0], autosaves(entry)), (200, [f"{CY}|Typed"]))


def what_somebody_types_keeps_nobody_waiting(number):
    """Sixteen windows of one person send what is typed into one entry as fast as they are answered. An editor's saves
    of the entry, and changes of the person's account, come through beside them. (While an autosave held both with
    others, PostgreSQL let each next one pass whoever had to hold them alone: an editor's save was given up after eight
    seconds, and a change of the account took ten.)"""
    scenario = "what somebody types beside an editor's saves"
    cys = [login("contributor@example.test") for _ in range(16)]
    eves = login("editor@example.test")
    entry = add(cys[0], f"{RUN} busy {number}")
    body = "<p>" + "Words and more words. " * 9000 + "</p>"
    # Whoever is passed over waits until the typing ends: it goes on for twice as long as anybody may wait.
    most = 3
    ends, kept, slowest = time.monotonic() + 2 * most, [], {"save": 0.0, "account": 0.0}

    def types(session):
        turn = 0
        while time.monotonic() < ends:
            turn += 1
            kept.append(typed(session, entry, f"Typed {turn}", body)[0])

    def timed(what, send):
        while time.monotonic() < ends:
            began = time.monotonic()
            send()
            slowest[what] = max(slowest[what], time.monotonic() - began)

    title = f"{RUN} busy {number}"
    saved = lambda: expect(scenario, "the editor's save", call(eves, "PUT", f"/admin/posts/{entry}/edit",
                                                              fields(title))[0], 302)
    threads = [threading.Thread(target=types, args=(session,)) for session in cys]
    threads += [threading.Thread(target=timed, args=("save", saved)),
                threading.Thread(target=timed, args=("account", lambda: sql(f"update accounts set staff = staff, "
                                                                            f"name = name where id = {CY}")))]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    expect(scenario, "the autosaves' answers", set(kept), {200})
    for what, took in slowest.items():
        if took > most:
            wrong.append(f"{scenario}: the {what} took {took:.1f}s beside {len(kept)} autosaves")


def saves_of_one_entry_at_once_leave_every_version(number):
    """Eight saves of one entry in the same moment, each with its own title: whatever their order, every title but
    the last is an earlier version, and none is there twice."""
    scenario = "eight saves of one entry at once"
    people = [login(email) for email in ("editor@example.test", "admin@example.test")]
    title = f"{RUN} reworded {number}"
    entry = add(people[0], title)
    names = [f"{title} by {which}" for which in range(8)]
    answers = at_once(8, lambda which: call(people[which % 2], "PUT", f"/admin/posts/{entry}/edit",
                                            fields(names[which], body=f"<p>{which}</p>"))[0])
    expect(scenario, "the answers", answers, [302] * 8)
    there = versions(entry)
    expect(scenario, "the first version", there[:1], [title])
    expect(scenario, "every title, in a version or in the entry", sorted([*there, row(entry)[0]]), sorted([title, *names]))
    # Each version names whoever wrote it: an even one the editor, an odd one the administrator.
    wrote = [PEOPLE["editor@example.test"], PEOPLE["admin@example.test"]]
    by = sql(f"select concat(title, '|', written_by) from content_revisions where entry_id = {entry} order by id")
    expect(scenario, "who wrote each", by,
           [f"{name}|{wrote[0] if name == title else wrote[int(name[-1]) % 2]}" for name in there])


def two_windows_and_a_save_at_once(number):
    """One person types in two windows, eight autosaves at once, while somebody else saves the entry and the entry's
    neighbours are saved: one row is kept for them, nothing fails, and the database ends no transaction."""
    scenario = "autosaves of one person at once, beside saves"
    eves, adas = login("editor@example.test"), login("admin@example.test")
    title = f"{RUN} windows {number}"
    entries = [add(eves, f"{title} {which}") for which in range(5)]
    ended = deadlocks()

    def one_of_them(which):
        if which < 8:
            return typed(eves, entries[0], f"Typed {which}", f"<p>{which}</p>" * 400)[0]
        entry = entries[(which - 8) % 5]
        return call(adas, "PUT", f"/admin/posts/{entry}/edit", fields(f"{title} saved {which}"))[0]

    for _ in range(3):
        answers = at_once(18, one_of_them)
        expect(scenario, "the answers", sorted(answers), [200] * 8 + [302] * 10)
        kept = sql(f"select concat(user_id, '|', title, '|', substr(body, 1, 8)) from content_autosaves "
                   f"where entry_id = {entries[0]}")
        expect(scenario, "how many are kept", len(kept), 1)
        whose, words, body = kept[0].split("|")
        expect(scenario, "whose it is, and that it is of one window", (int(whose), f"<p>{words[-1]}</p>"),
               (PEOPLE["editor@example.test"], body))
    expect(scenario, "the transactions the server ended", deadlocks() - ended, 0)


# For each group of requests that was sent at once: whether all of them were on their way before the first was answered.
TOGETHER = []


def at_once(count, send):
    """Sends `send(number)` `count` times at the same moment, and returns the answers."""
    answers, sent, answered = [], [], []
    gate = threading.Barrier(count)

    def one_of_them(number):
        gate.wait()
        sent.append(time.monotonic())
        answer = send(number)
        answered.append(time.monotonic())
        answers.append(answer)

    threads = [threading.Thread(target=one_of_them, args=(number,)) for number in range(count)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    TOGETHER.append(bool(answered) and max(sent) < min(answered))
    return answers


def many_adds_of_one_title(number):
    """Twelve posts with one title, published at the same moment. Each one that is added has a slug of
    its own; one that lost its slug to another in the same instant is told so and adds nothing; none
    fails. Twelve drafts of one title are all added, under the one slug: a draft has no address yet."""
    scenario = "twelve posts of one title at once"
    eves = login("editor@example.test")
    title = f"{RUN} same {number}"
    answers = at_once(12, lambda _: call(eves, "POST", "/admin/posts", fields(title, "publish")))
    added = sum(1 for status, location in answers if is_added(status, location))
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
                                                         if is_added(status, location)), 12)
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


def pages_moved_under_each_other(number, screen="pages"):
    """Pages moved under each other at the same moment: two that each ask to go under the other, three
    in a ring, and a line that two moves at once would make deeper than ten levels.

    A move looks with nothing held, and then holds its own page and the line of pages above the parent
    it asks for in one statement, by their keys and in the order of their keys. So two moves that would
    close a loop ask for the same rows in the same order: one holds them first and is made, and the
    other then finds the line changed, looks again, and finds its own page in it. One of them is
    refused, no page is ever its own ancestor, and the database has no deadlock to break: its own
    count of them is what it was. With nothing held, 13 to 20 of 20
    such tries end in a loop: here each shape is sent several times a round, and a single
    loop is a round that ended wrong. Returns how many of the moves were made."""
    scenario = f"{screen} moved under each other at the same moment"
    eves = login("editor@example.test")
    made = 0
    before = deadlocks()
    for take in range(MOVES_AT_ONCE):
        for size in (2, 3):
            titles = [f"{RUN} ring {number} {take} {size} {place}" for place in range(size)]
            pages = [add(eves, title, "publish", screen) for title in titles]
            # Each asks to go under the next, and the last under the first.
            answers = at_once(size, lambda which: call(
                eves, "PUT", f"/admin/{screen}/{pages[which]}/edit",
                fields(titles[which], "publish", parent=str(pages[(which + 1) % size]))))
            expect(scenario, f"the answers to {size} moves", sorted(status for status, _ in answers), [302] * size)
            lines = [above(page) for page in pages]
            moved = sum(1 for line in lines if line)
            made += moved
            expect(scenario, f"no page of the {size} is its own ancestor",
                   any(page in line for page, line in zip(pages, lines)), False)
            # All but one of a ring can be made; at least one is.
            expect(scenario, f"how many of the {size} moves were made ({moved})", 1 <= moved < size, True)
            for path in (f"/admin/{screen}", f"/admin/{screen}/new", f"/admin/{screen}/{pages[0]}/edit"):
                expect(scenario, f"{path} after the moves", opens(eves, path), 200)
    # Two lines of five levels each: the top of each is moved under the bottom of the other. One move
    # alone makes a line of ten, which is the most there may be; both would make a loop.
    for take in range(2):
        lines = []
        for which in range(2):
            line = []
            for level in range(5):
                parent = str(line[-1]) if line else ""
                line.append(add(eves, f"{RUN} deep {number} {take} {which} {level}", "draft", screen, parent=parent))
            lines.append(line)
        answers = at_once(2, lambda which: call(
            eves, "PUT", f"/admin/{screen}/{lines[which][0]}/edit",
            fields(f"{RUN} deep {number} {take} {which} 0", "draft", parent=str(lines[1 - which][4]))))
        expect(scenario, "the answers to the two deep moves", sorted(status for status, _ in answers), [302, 302])
        for line in lines:
            walked = above(line[4])
            expect(scenario, f"a line is ten levels at most ({len(walked) + 1})", len(walked) + 1 <= 10, True)
            expect(scenario, "the bottom of a line is not above itself", line[4] in walked, False)
    expect(scenario, "transactions the server ended to break a deadlock", deadlocks() - before, 0)
    return made


def a_move_waits_for_the_line_above_its_parent_and_an_add_for_nothing(number):
    """While another session holds the row of one page: a second page is moved under a third, and a page
    is deleted, and neither waits, because neither asks for that row. A page is added under the held
    page, and is made at once: an add holds no row of any page and waits for none. Then a page is moved
    under the held page: it waits until the row is let go, since a move holds the line above the
    parent it asks for, and is then made."""
    scenario = "a page moved while another page's row is held"
    eves = login("editor@example.test")
    held, moved_page, other, doomed = (add(eves, f"{RUN} tree {number} {name}", "draft", "pages")
                                       for name in ("held", "moved", "other", "doomed"))
    call(eves, "POST", "/admin/pages/bulk", {"action": "trash", "ids[]": [str(doomed)]})
    title = f"{RUN} tree {number} moved"
    answers, still_held = answered_while(Holder().take(held), lambda: [
        call(eves, "PUT", f"/admin/pages/{moved_page}/edit", fields(title, parent=str(other))),
        call(eves, "POST", "/admin/pages/bulk", {"action": "delete", "ids[]": [str(doomed)]}),
        call(eves, "POST", "/admin/pages", fields(f"{RUN} tree {number} new", parent=str(held))),
    ])
    expect(scenario, "the answers of what asks nothing of the held page", [status for status, _ in answers],
           [302, 302, 302])
    expect(scenario, "the moved page's parent", row(moved_page)[2], other)
    expect(scenario, "all three were answered while the row was still held", still_held, True)
    expect(scenario, "the new page's parent",
           one(f"select coalesce(parent_id, 0) from {TABLE} where title = '{RUN} tree {number} new'"), str(held))
    # A move under the held page waits for it, and is answered only after the row was let go.
    under, waited = answered_after(
        Holder().take(held),
        lambda: call(eves, "PUT", f"/admin/pages/{moved_page}/edit", fields(title, parent=str(held))))
    expect(scenario, "the answer of a move under the held page", under[0], 302)
    expect(scenario, "it waited for the row to be let go", waited, True)
    expect(scenario, "the moved page's parent, then", row(moved_page)[2], held)


def a_line(eves, name, levels):
    """A line of published pages, each under the one before: their keys, the top one first."""
    line = []
    for level in range(levels):
        line.append(add(eves, f"{name} {level}", "publish", "pages", parent=str(line[-1]) if line else ""))
    return line


def a_parent_that_is_refused_holds_nothing(number):
    """While another session holds the top page of a line: a page is added under the page at the bottom
    of that line, which is in the Trash, another page is moved under it, and a page is added under a
    key that is no page's. Each is refused, since none of those parents is one to choose, and none
    waits: a parent is judged by a look that holds nothing, and only a move to a parent that is the
    person's to choose holds anything, its own page included. (With the line held first and the question asked
    afterwards, whoever can add a page would hold the rows of pages they aren't shown by naming their keys,
    each refused request for as long as it takes, and wait behind whoever is changing that line.)

    The control: a page moved under a page of that line that is one to choose does wait for the held
    row, and is then made."""
    scenario = "a parent that is not the person's to choose"
    eves = login("editor@example.test")
    line = a_line(eves, f"{RUN} refused {number}", 4)
    top, chosen, bottom = line[0], line[2], line[3]
    call(eves, "POST", "/admin/pages/bulk", {"action": "trash", "ids[]": [str(bottom)]})
    other_title, new_title = f"{RUN} refused {number} other", f"{RUN} refused {number} new"
    other = add(eves, other_title, "draft", "pages")
    answers, unheld = answered_while(Holder().take(top), lambda: [
        call(eves, "POST", "/admin/pages", fields(new_title, parent=str(bottom))),
        call(eves, "PUT", f"/admin/pages/{other}/edit", fields(other_title, parent=str(bottom))),
        call(eves, "POST", "/admin/pages", fields(new_title, parent="999999999")),
    ])
    expect(scenario, "where the three refused requests were sent back to",
           [location.rsplit("/admin/", 1)[-1] for _, location in answers],
           ["pages/new", f"pages/{other}/edit", "pages/new"])
    expect(scenario, "all three were answered while the top of the line was still held", unheld, True)
    expect(scenario, "pages added under a parent that is none", sql(f"select count(*) from {TABLE} where title = '{new_title}'"), ["0"])
    expect(scenario, "the other page's parent", row(other)[2], 0)
    answer, waited = answered_after(
        Holder().take(top),
        lambda: call(eves, "PUT", f"/admin/pages/{other}/edit", fields(other_title, parent=str(chosen))))
    expect(scenario, "the answer to a move under a page of the line", answer[0], 302)
    expect(scenario, "it waited for the held row of the line", waited, True)
    expect(scenario, "the other page's parent, then", row(other)[2], chosen)


def a_line_that_changes_while_it_is_waited_for_is_not_taken(number):
    """A page is moved under the bottom of a line of nine, where it just fits, while another session holds
    the top of that line; that session then puts the top page under another page, which makes the line
    one of ten, and lets go. The move looked at the line with nothing held, and judged it; what it then
    holds is another line. It is run again from its look, reads the line as it is now, and is
    refused: under that parent the page would be the eleventh level. Nothing is moved. (Taken as it was
    first judged, the page would stand an eleventh level deep.)

    The same for the parent itself: it is moved to the Trash while a move waits for it, and the move is
    refused, since a page in the Trash is none to choose."""
    scenario = "a line that changes while a move waits for it"
    eves = login("editor@example.test")
    line = a_line(eves, f"{RUN} changed {number}", 9)
    elsewhere = add(eves, f"{RUN} changed {number} elsewhere", "publish", "pages")
    title = f"{RUN} changed {number} moved"
    moved = add(eves, title, "draft", "pages")
    edit = f"/admin/pages/{moved}/edit"
    under_the_bottom = lambda: call(eves, "PUT", edit, fields(title, parent=str(line[8])))
    answer, waited = answered_after(Holder().take(line[0]), under_the_bottom,
                                    f"update {TABLE} set parent_id = {elsewhere} where id = {line[0]}")
    expect(scenario, "the move waited for the held top of the line", waited, True)
    expect(scenario, "where the move was sent back to", answer[1].rsplit("/admin/", 1)[-1], f"pages/{moved}/edit")
    expect(scenario, "the page that was to be moved under the line that changed", row(moved)[2], 0)
    expect(scenario, "how deep the line under the page it was put under is", len(above(line[8])) + 1, 10)
    # With the top of the line back where it was, the same move is made.
    sql(f"update {TABLE} set parent_id = null where id = {line[0]}")
    answer = under_the_bottom()
    expect(scenario, "the same move, sent again", (answer[0], row(moved)[2]), (302, line[8]))
    # The parent itself, gone to the Trash while a move waited for its row.
    other_title = f"{RUN} changed {number} late"
    other = add(eves, other_title, "draft", "pages")
    answer, waited = answered_after(
        Holder().take(line[1]),
        lambda: call(eves, "PUT", f"/admin/pages/{other}/edit", fields(other_title, parent=str(line[1]))),
        f"update {TABLE} set status = 'trash', trashed_status = 'publish', public_slug = null where id = {line[1]}")
    expect(scenario, "the move waited for the held parent", waited, True)
    expect(scenario, "where the second move was sent back to", answer[1].rsplit("/admin/", 1)[-1], f"pages/{other}/edit")
    expect(scenario, "the page that was to go under a parent that went to the Trash", row(other)[2], 0)
    # What is under the moved page, grown while its move waited. A page with three levels under it goes
    # under the bottom of a line of five, where it fits: nine levels. While the move waits for the top of
    # that line, a page with a child of its own is put under the moved page's deepest page. No row the
    # move holds has changed, so nothing sends it back to its look: it is the count of the levels under
    # the page, taken again behind the hold, that refuses what would now be an eleventh level. (With the
    # count of the look alone, the move was made: a removal run here showed it.)
    name = f"{RUN} grown {number}"
    short = a_line(eves, f"{name} line", 5)
    heavy = a_line(eves, f"{name} heavy", 4)
    late = a_line(eves, f"{name} late", 2)
    answer, waited = answered_after(
        Holder().take(short[0]),
        lambda: call(eves, "PUT", f"/admin/pages/{heavy[0]}/edit", fields(f"{name} heavy 0", "publish", parent=str(short[4]))),
        f"update {TABLE} set parent_id = {heavy[3]} where id = {late[0]}")
    expect(scenario, "the move waited for the held top of the short line", waited, True)
    expect(scenario, "the page whose levels grew while its move waited", row(heavy[0])[2], 0)
    expect(scenario, "how deep the deepest page under it stands", len(above(late[1])) + 1, 6)


# Sixteen senders of refused adds, a dozen each, beside one editor's ten bulk actions.
FLOOD, FLOOD_ADDS, FLOOD_ACTIONS = 16, 12, 10


def refused_parents_beside_an_editors_changes(number):
    """A flood of adds that name a parent which is none to choose, the page in the Trash at the bottom of
    a line of ten, while an editor moves the nine pages above it to the Trash and restores them, ten
    times. The refused adds hold nothing, so the editor's actions wait for none of them and the server
    ends no transaction: its own count of deadlocks is what it was. (With the line held before the
    parent is judged, in the order the walk goes, 13 to 56 transactions are ended in such
    a flood, and an editor's action is answered "Other changes ... were in the way".) Returns the slowest
    of the editor's actions, in seconds."""
    scenario = "refused parents beside an editor's changes"
    eves = login("editor@example.test")
    senders = [login("editor@example.test") for _ in range(FLOOD)]
    line = a_line(eves, f"{RUN} flood {number}", 10)
    bottom, above = line[9], line[:9]
    call(eves, "POST", "/admin/pages/bulk", {"action": "trash", "ids[]": [str(bottom)]})
    new_title = f"{RUN} flood {number} new"
    before = deadlocks()
    actions, refused = [], []

    def one_of_them(which):
        if which == FLOOD:
            for turn in range(FLOOD_ACTIONS):
                started = time.monotonic()
                status, _ = call(eves, "POST", "/admin/pages/bulk",
                                 {"action": ("trash", "restore")[turn % 2], "ids[]": [str(page) for page in above]})
                actions.append((status, time.monotonic() - started))
        else:
            for _ in range(FLOOD_ADDS):
                refused.append(call(senders[which], "POST", "/admin/pages", fields(new_title, parent=str(bottom)))[0])

    at_once(FLOOD + 1, one_of_them)
    ended = deadlocks() - before
    expect(scenario, "the editor's answers that were not a redirect", [status for status, _ in actions if status != 302], [])
    expect(scenario, "how many of the editor's actions were answered", len(actions), FLOOD_ACTIONS)
    expect(scenario, "the refused adds that were not sent back to their form", [status for status in refused if status != 302], [])
    expect(scenario, "how many refused adds were answered", len(refused), FLOOD * FLOOD_ADDS)
    expect(scenario, "pages added under the page in the Trash", sql(f"select count(*) from {TABLE} where title = '{new_title}'"), ["0"])
    expect(scenario, "transactions the server ended to break a deadlock", ended, 0)
    # The last action restored them: each of the nine is a draft, where it was in the line.
    expect(scenario, "the nine pages after the last action",
           sql(f"select count(*) from {TABLE} where id in ({', '.join(str(page) for page in above)}) and status = 'draft'"), ["9"])
    slowest = max((took for _, took in actions), default=0.0)
    expect(scenario, f"none of the editor's actions waited long (the slowest took {slowest:.2f}s)", slowest < 5, True)
    return slowest


ADDS_AT_ONCE = 16


def pages_added_under_one_deep_page_at_once(number):
    """Sixteen pages added at the same moment under the ninth page of a line. An add holds no row of any
    page: every one is made, none waits for another, and the server ends no transaction. (When an add
    holds the line above its parent in the order a walk up the line reads it, sixteen are ended in such
    a moment.)"""
    scenario = "pages added under one deep page at once"
    eves = login("editor@example.test")
    line = a_line(eves, f"{RUN} under {number}", 9)
    title = f"{RUN} under {number} new"
    before = deadlocks()
    answers = at_once(ADDS_AT_ONCE, lambda which: call(eves, "POST", "/admin/pages", fields(f"{title} {which}", parent=str(line[8]))))
    ended = deadlocks() - before
    expect(scenario, "the answers", sorted(status for status, _ in answers), [302] * ADDS_AT_ONCE)
    expect(scenario, "the pages under the ninth page",
           sql(f"select count(*) from {TABLE} where title like '{title} %' and parent_id = {line[8]}"), [str(ADDS_AT_ONCE)])
    expect(scenario, "transactions the server ended to break a deadlock", ended, 0)


# Four senders of adds that are made, beside one editor's twelve moves.
ADDERS, MOVES_BESIDE = 4, 12


def allowed_adds_beside_an_editors_moves(number):
    """Pages root > A > B > D and root > S. Four senders go on adding pages under D, each add allowed and
    made, while an editor moves B between S and A twelve times. An add holds no row, so no move waits
    for one or is ended by one: every move is made, none is answered "Other changes ... were in the
    way" or "save again", and the server ends no transaction. (When an add holds the line above its parent from its
    lowest key and a move holds its own page first, 0 to 2 of 12 such moves are made on MySQL
    with two to four senders, and 30 to 220 transactions are ended a run.) Returns how many pages were
    added meanwhile."""
    scenario = "allowed adds beside an editor's moves"
    eves = login("editor@example.test")
    senders = [login("editor@example.test") for _ in range(ADDERS)]
    name = f"{RUN} beside {number}"
    root = add(eves, f"{name} root", "publish", "pages")
    a, s_page = (add(eves, f"{name} {which}", "publish", "pages", parent=str(root)) for which in ("a", "s"))
    b = add(eves, f"{name} b", "publish", "pages", parent=str(a))
    d = add(eves, f"{name} d", "publish", "pages", parent=str(b))
    before = deadlocks()
    moves, added, done = [], [], threading.Event()

    def one_of_them(which):
        if which == ADDERS:
            for turn in range(MOVES_BESIDE):
                target = (s_page, a)[turn % 2]
                status, location = call(eves, "PUT", f"/admin/pages/{b}/edit",
                                        fields(f"{name} b", "publish", parent=str(target)))
                moves.append((status, row(b)[2] == target))
            done.set()
        else:
            turn = 0
            while not done.is_set() or turn < 3:
                added.append(call(senders[which], "POST", "/admin/pages",
                                  fields(f"{name} new {which} {turn}", parent=str(d)))[0])
                turn += 1

    at_once(ADDERS + 1, one_of_them)
    ended = deadlocks() - before
    expect(scenario, "the editor's answers that were not a redirect", [status for status, _ in moves if status != 302], [])
    expect(scenario, "how many of the editor's moves were made", sum(1 for _, made in moves if made), MOVES_BESIDE)
    expect(scenario, "the adds that were not answered with a redirect", [status for status in added if status != 302], [])
    expect(scenario, "the pages added under the deep page, against the adds sent",
           sql(f"select count(*) from {TABLE} where title like '{name} new %' and parent_id = {d}"), [str(len(added))])
    expect(scenario, "transactions the server ended to break a deadlock", ended, 0)
    expect(scenario, "the deep page is not above itself", d in above(d), False)
    return len(added)


# Four senders of moves, eight each, beside one editor's eight bulk actions over the same line.
MOVERS, MOVES_EACH, ACTIONS_BESIDE = 4, 8, 8


def moves_beside_an_editors_bulk_actions(number):
    """A line of four published pages. Four senders each move a page of their own between the third
    page of the line and the top, eight times, while an editor moves the first two pages of the line to
    the Trash and restores them, eight times. A move holds its own page and the line above its parent
    by their keys, and a bulk action its ticked pages by theirs: every change over these pages asks for
    them in one order, so they wait for each other and none is ended. The server's own count of
    deadlocks is what it was, every bulk action is made, and every move is answered. Returns the
    slowest of the editor's actions, in seconds."""
    scenario = "moves beside an editor's bulk actions over the same line"
    eves = login("editor@example.test")
    senders = [login("editor@example.test") for _ in range(MOVERS)]
    name = f"{RUN} mixed {number}"
    line = a_line(eves, name, 4)
    own = [add(eves, f"{name} own {which}", "draft", "pages") for which in range(MOVERS)]
    before = deadlocks()
    actions, moves = [], []

    def one_of_them(which):
        if which == MOVERS:
            for turn in range(ACTIONS_BESIDE):
                started = time.monotonic()
                status, _ = call(eves, "POST", "/admin/pages/bulk",
                                 {"action": ("trash", "restore")[turn % 2], "ids[]": [str(line[0]), str(line[1])]})
                actions.append((status, time.monotonic() - started))
        else:
            for turn in range(MOVES_EACH):
                parent = str(line[2]) if turn % 2 == 0 else ""
                moves.append(call(senders[which], "PUT", f"/admin/pages/{own[which]}/edit",
                                  fields(f"{name} own {which}", parent=parent))[0])

    at_once(MOVERS + 1, one_of_them)
    ended = deadlocks() - before
    expect(scenario, "the editor's answers that were not a redirect", [status for status, _ in actions if status != 302], [])
    expect(scenario, "how many of the editor's actions were answered", len(actions), ACTIONS_BESIDE)
    expect(scenario, "the moves that were not answered with a redirect", [status for status in moves if status != 302], [])
    expect(scenario, "how many moves were answered", len(moves), MOVERS * MOVES_EACH)
    expect(scenario, "transactions the server ended to break a deadlock", ended, 0)
    # The last action restored them, and the last move of each page took it to the top.
    expect(scenario, "the two pages after the last action",
           sql(f"select count(*) from {TABLE} where id in ({line[0]}, {line[1]}) and status = 'draft'"), ["2"])
    expect(scenario, "the senders' pages after their last move", [row(page)[2] for page in own], [0] * MOVERS)
    slowest = max((took for _, took in actions), default=0.0)
    expect(scenario, f"none of the editor's actions waited long (the slowest took {slowest:.2f}s)", slowest < 5, True)
    return slowest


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
        # The slug first. Then the save, which takes the entry's row and comes to wait for the slug;
        # the server says when it does. Only then does the other session ask for the entry's row.
        # The other session writes a few rows of its own first. MySQL and MariaDB end whichever of the
        # two has done less, and with one row written by each it is a toss between them.
        weight = planted(f"{RUN} dl {number} {attempt} w", 8, PEOPLE["editor@example.test"])
        other = Holder()
        other.run(f"update {TABLE} set menu_order = menu_order + 1 where id in ({', '.join(str(row) for row in weight)})")
        other.run(f"update {TABLE} set slug = '{slug}', public_slug = '{slug}' where id = {holder_of_the_slug}")
        box = {}
        save = threading.Thread(target=lambda: box.update(answer=call(
            eves, "PUT", f"/admin/posts/{entry}/edit", fields(f"{RUN} dl {number} {attempt} b", "publish", slug=slug))))
        save.start()
        once_one_waits()
        other.run(f"select id from {TABLE} where id = {entry} for update")
        ended = other.failed
        if not ended:
            other.run("commit")
        other.close()
        save.join()
        answer = box["answer"]
        if ended:
            # The database chose the other session this time, and the save was never ended.
            continue
        expect(scenario, "the save's answer", answer[0], 302)
        expect(scenario, "the entry's public slug", one(f"select coalesce(public_slug, 'none') from {TABLE} where id = {entry}"),
               f"{slug}-2")
        return
    wrong.append(f"{scenario}: the database never ended the save in three goes, so the round shows nothing")


def a_change_that_waits_too_long_is_given_up_at_the_server_too(number):
    """A bulk action holds one post and waits for another, which a session keeps. It is given up after its eight
    seconds, and so is its statement at the server: the first post is free again while the second is still kept, no
    session waits for anything, and nothing of the action is made once the second is let go."""
    scenario = "a change that waits longer than it may"
    eves, cys = login("editor@example.test"), login("editor@example.test")
    first, second = (add(eves, f"{RUN} long {number} {which}") for which in ("a", "b"))
    holder = Holder().take(second)
    with concurrent.futures.ThreadPoolExecutor(1) as pool:
        began = time.monotonic()
        action = pool.submit(call, eves, "POST", "/admin/posts/bulk", {"action": "trash", "ids[]": [str(first), str(second)]},
                             "application/json")
        once_one_waits()
        answer = action.result()
        took = time.monotonic() - began
    expect(scenario, "the action's answer", answer,
           (504, {"message": "This took too long and was given up. Nothing was changed: send it again.", "nothing_changed": True}))
    expect(scenario, f"whether its eight seconds were kept ({took:.1f}s)", 7 <= took <= 12, True)
    began = time.monotonic()
    saved = call(cys, "PUT", f"/admin/posts/{first}/edit", fields(f"{RUN} long {number} a saved"))
    expect(scenario, "a save of the first post beside it", saved[0], 302)
    expect(scenario, "whether that save waited", time.monotonic() - began >= 3, False)
    expect(scenario, "the sessions that wait for a lock", waiting_for_a_lock(), 0)
    holder.let_go()
    time.sleep(1)
    expect(scenario, "the first post", row(first)[:2], (f"{RUN} long {number} a saved", "draft"))
    expect(scenario, "the second post", row(second)[:2], (f"{RUN} long {number} b", "draft"))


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

    This is the load under which they end each other where that isn't so. On PostgreSQL, with the rows held in
    the order the table gives them: 78 transactions ended and 12 of 120 actions answered with an error. On
    MySQL and MariaDB, with the order asked for and the server left to choose its own way to the rows: 48 and
    137 ended. Returns the slowest answer, in seconds."""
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


def deletions_of_other_entries_at_once(number):
    """Eight people each delete twenty-five posts of the same two hundred for good, none of them another's, at the
    same moment. Nobody names a row that somebody else does, so nobody waits for anybody: every post is gone, and the
    server ends no transaction to break a deadlock.

    With the rows named in a list and the server told which index to use, MySQL read the whole table for each of them,
    and each held what the next was waiting for. Returns the slowest answer, in seconds."""
    scenario = "deletions of other entries at once"
    people = [login("editor@example.test") for _ in range(PILE_PEOPLE)]
    entries = planted(f"{RUN} gone {number}", PILE_ENTRIES, PEOPLE["editor@example.test"])
    sql(f"update {TABLE} set status = 'trash', trashed_status = 'draft' where title like '{RUN} gone {number} %'")
    before = deadlocks()
    answers = []

    def one_person(which):
        started = time.monotonic()
        status, _ = call(people[which], "POST", "/admin/posts/bulk",
                         {"action": "delete", "ids[]": [str(entry) for entry in entries[which::PILE_PEOPLE]]})
        answers.append((status, time.monotonic() - started))

    at_once(PILE_PEOPLE, one_person)
    ended = deadlocks() - before
    expect(scenario, "the answers", [status for status, _ in answers], [302] * PILE_PEOPLE)
    expect(scenario, "posts that are still there",
           one(f"select count(*) from {TABLE} where title like '{RUN} gone {number} %'"), "0")
    expect(scenario, "transactions the server ended to break a deadlock", ended, 0)
    return max(took for _, took in answers)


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
    it is still held, and the contributor's own post is moved. (With the row taken first and the question asked
    afterwards, the lowest role could keep anyone's rows held.)

    The contributor then ticks forty posts of their own and nothing else. The rows named are the rows held,
    on every server: MySQL, left to choose its own way to forty of a kind's rows, goes by the index on the
    kind and waits for the held row, which nobody ticked (4.4 s where it now takes 0.06 s)."""
    scenario = "a row that isn't the person's to act on"
    eves, cys = login("editor@example.test"), login("contributor@example.test")
    hidden = add(eves, f"{RUN} hidden {number}")
    own = add(cys, f"{RUN} mine {number}")
    many = planted(f"{RUN} many {number}", 40, CY)
    answers, still_held = answered_while(Holder().take(hidden), lambda: [
        call(cys, "POST", "/admin/posts/bulk", {"action": "trash", "ids[]": [str(hidden), str(own)]}),
        call(cys, "PUT", f"/admin/posts/{hidden}/edit", fields("Taken")),
        call(cys, "POST", "/admin/posts/bulk", {"action": "delete", "ids[]": [str(hidden)]}),
        call(cys, "POST", "/admin/posts/bulk", {"action": "trash", "ids[]": [str(entry) for entry in many]}),
    ])
    expect(scenario, "the answers", [status for status, _ in answers], [302, 404, 302, 302])
    expect(scenario, "all four were answered while the row was still held", still_held, True)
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
        # No line is looked for where no log was named, as for a save.
        before = None if LOG is None else 0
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


def runs(process):
    """Whether the process is still there. One that ended and that its parent has not asked after yet is not."""
    state = subprocess.run(["ps", "-o", "state=", "-p", str(process)], capture_output=True, text=True, check=False)
    return state.stdout.strip()[:1] not in ("", "Z")


WITHOUT_A_CATEGORY = (
    "select count(*) from content_entries where type = 'post' and not exists (select 1 from taggables join tags "
    "on tags.id = taggables.tag_id where taggable_type = 'content_entry' and taggable_id = content_entries.id "
    "and tags.type = 'content_category')")


def a_copy_told_to_stop_ends_what_is_on_its_way():
    """Clients send two saves and leave, and the application is told to stop, as a deployment tells it, while both
    wait for their rows.

    Somebody else has moved the page by the time the first save gets its row, so that save is run again in a
    transaction of its own: between the two it holds nothing that a stop would wait for by itself. It is made all the
    same, with its line, before the process ends. The other save gets its row a moment after the application has
    waited as long as it may: by then it has been ended, and it is not made."""
    scenario = "a save on its way when the application is told to stop"
    ada = login("admin@example.test")
    above, page = add(ada, f"{RUN} above", screen="pages"), add(ada, f"{RUN} page", screen="pages")
    late = add(ada, f"{RUN} late")
    title = f"{RUN} saved at the stop"
    before, before_late = lines_for(page), lines_for(late)
    # And posts of a deleted category are being filed: that goes on for as long as there are some, and nobody waits
    # for the rest of them.
    call(ada, "POST", "/admin/posts", fields(f"{RUN} for the default at the stop"))
    doomed = category(ada, f"{RUN} at the stop")
    planted(f"{RUN} left at the stop", 400, PEOPLE["admin@example.test"])
    for _ in range(3):
        kept = "type, title, slug, body, excerpt, status, author_id, menu_order, published_at, month, created_at, updated_at"
        sql(f"insert into {TABLE} ({kept}) select {kept} from {TABLE} where title like '{RUN} left at the stop %'")
    sql(f"insert into taggables (tag_id, taggable_type, taggable_id) select {doomed}, 'content_entry', id "
        f"from {TABLE} where title like '{RUN} left at the stop %'")
    call(ada, "POST", f"{CATEGORIES}/bulk", {"action": "delete", "ids[]": str(doomed)})
    holder, holds_on = Holder().take(page), Holder().take(late)
    hang_up(ada, "PUT", f"/admin/pages/{page}/edit", fields(title), after=0.5)
    hang_up(ada, "PUT", f"/admin/posts/{late}/edit", fields(f"{RUN} too late"), after=0.5)
    until = time.monotonic() + 30
    while waiting_for_a_lock() < 2:
        assert time.monotonic() < until, "the two saves did not come to wait for their rows in 30s"
        time.sleep(0.05)
    os.kill(SITE, signal.SIGTERM)
    told_at = time.monotonic()
    time.sleep(0.5)
    expect(scenario, "whether the process waits for the saves", runs(SITE), True)
    holder.let_go(f"update {TABLE} set parent_id = {above} where id = {page}")
    time.sleep(1.5)
    left = int(one(WITHOUT_A_CATEGORY))
    # Past the limit, and inside the second the framework gives itself to close: let go later, and the row would be
    # nobody's any more, whatever had become of the save.
    time.sleep(max(0, told_at + STOP_WAITS + 0.35 - time.monotonic()))
    holds_on.let_go()
    while runs(SITE) and time.monotonic() - told_at < 30:
        time.sleep(0.05)
    expect(scenario, "whether the process has ended", runs(SITE), False)
    expect(scenario, "the page's title", row(page)[0], title)
    expect(scenario, "the title of the entry whose row came too late", row(late)[0], f"{RUN} late")
    expect(scenario, "whether posts were left to file", left > 0, True)
    expect(scenario, "the posts left to file, some seconds later", int(one(WITHOUT_A_CATEGORY)), left)
    expect(scenario, "whether it is written down that some are",
           one("select count(*) from content_state where unfiled_at is not null"), "1")
    if before is not None:
        expect(scenario, "the lines the save left", lines_for(page) - before, 1)
        expect(scenario, "the lines the save that was not made left", lines_for(late) - before_late, 0)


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


CATEGORIES = "/admin/categories"


def category(session, name, parent=None):
    """Adds a category through its screen, and returns its key."""
    form = {"values[name]": name, "values[parent]": "" if parent is None else str(parent)}
    status, location = call(session, "POST", CATEGORIES, form)
    assert status in (302, 303) and location.endswith(CATEGORIES), (name, status, location)
    # The slug its name makes, which is the name in small letters with a hyphen for each space.
    return int(one(f"select tag_id from content_terms where kind = 'content_category' and slug = '{as_slug(name)}'"))


def as_slug(name):
    return name.lower().replace(" ", "-")


def a_move(session, term, name, parent):
    """Sends a category's form with `parent` in it."""
    return call(session, "PUT", f"{CATEGORIES}/{term}/edit",
                {"values[name]": name, "values[slug]": as_slug(name), "values[parent]": str(parent or "")})


def parents():
    """What every category is under, as the table has it now."""
    found = sql("select concat(tag_id, '|', coalesce(parent_id, 0)) from content_terms where kind = 'content_category'")
    return {int(term): int(parent) for term, parent in (line.split("|") for line in found)}


def a_tree(scenario):
    """Whether the categories are a tree, no more than ten levels deep, with one default category."""
    under = parents()
    for term in under:
        line, at = [term], under[term]
        while at != 0 and len(line) <= 20:
            line.append(at)
            at = under.get(at, 0)
        expect(scenario, f"category {term} is no deeper than ten levels, and in no loop ({len(line)})",
               len(line) <= 10, True)
    expect(scenario, "the default categories", len(default_categories()), 1)


def default_categories():
    return [int(term) for term in sql("select tag_id from content_terms where default_of = 'content_category'")]


def filed(entry):
    """The keys of what a post is filed under, categories and tags apart."""
    found = sql("select concat(tags.id, '|', tags.type) from taggables join tags on tags.id = taggables.tag_id "
                f"where taggable_type = 'content_entry' and taggable_id = {entry}")
    pairs = [line.split("|") for line in found]
    return ({int(term) for term, kind in pairs if kind == "content_category"},
            {int(term) for term, kind in pairs if kind == "content_tag"})


def posts_named(like):
    return [int(entry) for entry in sql(f"select id from {TABLE} where title like '{like}'")]


def one_new_tag_typed_on_many_posts_at_once(number):
    """Twelve posts added at the same moment with the same new tags, typed in different orders and capitals, and
    by some with a character in them that nobody sees.
    Each tag is made once and is on all of them: the index on the slug lets one change make it, and the
    others are run again and find it. A site's first posts do the same with the default category."""
    scenario = "one new tag typed on twelve posts at once"
    eves = login("editor@example.test")
    # As on a site that has never needed one.
    sql("delete from tags where id in (select tag_id from content_terms where default_of = 'content_category')")
    names = [f"{RUN} {word} {number}" for word in ("alpha", "beta", "gamma")]
    title = f"{RUN} tagged {number}"
    spelt = [str, str.upper, lambda name: name[:-3] + "\u200b" + name[-3:]]
    answers = at_once(12, lambda which: call(eves, "POST", "/admin/posts", fields(
        f"{title} {which}", tags=", ".join(random.sample([spelt[which % 3](name) for name in names], 3)))))
    added = sum(1 for status, location in answers if is_added(status, location))
    told_so = sum(1 for status, location in answers if status == 302 and location.endswith("/admin/posts/new"))
    expect(scenario, "every answer is an add or a message", added + told_so, 12)
    # The most tries a change has are three, and each time one of the twelve gets through.
    expect(scenario, f"most of them are added ({added})", added >= 6, True)
    slugs = "', '".join(as_slug(name) for name in names)
    made = [int(term) for term in sql(f"select tag_id from content_terms where kind = 'content_tag' and slug in ('{slugs}')")]
    expect(scenario, "the tags made", len(made), 3)
    in_spatie = int(one(f"select count(*) from tags where type = 'content_tag' and lower(cast(name as char(300))) like "
                        f"'%{RUN} %{number}%'"))
    expect(scenario, "and no other in Spatie's own table", in_spatie, 3)
    posts = posts_named(f"{title} %")
    expect(scenario, "the posts are the adds that were answered", len(posts), added)
    default = default_categories()
    expect(scenario, "the default category is made once", len(default), 1)
    for entry in posts:
        expect(scenario, "what a post is filed under", filed(entry), (set(default), set(made)))
    return added


def a_name_past_the_numbers_typed_at_once(number):
    """Eight posts added at the same moment with one new tag, whose address and every number behind it other names have
    already. It is made once all the same, and is on all that are added."""
    scenario = "a name past the numbers of its address typed on eight posts at once"
    eves = login("editor@example.test")
    accents = itertools.product("\u00e0\u00e1\u00e2\u00e3\u00e4", "\u00f2\u00f3\u00f4\u00f5\u00f6")
    for first, second in itertools.islice(accents, 21):
        call(eves, "POST", "/admin/tags", {"values[name]": f"{RUN} m{first}ng{second} {number}"})
    name = f"{RUN} mango {number}"
    base = as_slug(name)
    has = sql(f"select slug from content_terms where slug in ('{base}', '{base}-2', '{base}-21')")
    expect(scenario, "its address and the last number are others'", len(has), 3)
    title = f"{RUN} past the numbers {number}"
    answers = at_once(8, lambda which: call(eves, "POST", "/admin/posts", fields(f"{title} {which}", tags=name)))
    added = sum(1 for status, location in answers if is_added(status, location))
    # The most tries a change has are three, and each time one of the eight gets through.
    expect(scenario, f"some of them are added ({added})", added >= 3, True)
    key = hashlib.sha256(name.encode()).hexdigest()
    made = [int(term) for term in sql(f"select tag_id from content_terms where kind = 'content_tag' and name_key = '{key}'")]
    expect(scenario, "the tags made", len(made), 1)
    posts = posts_named(f"{title} %")
    expect(scenario, "the posts are the adds that were answered", len(posts), added)
    default = default_categories()
    for entry in posts:
        expect(scenario, "what a post is filed under", filed(entry), (set(default), set(made)))
    return added


def a_tag_added_eight_times_at_once(number):
    """One tag sent eight times at the same moment from the Tags screen, its address another's: it is there once, and
    whoever comes second is told that there is one."""
    scenario = "a tag whose address is another's added eight times at once"
    eves = login("editor@example.test")
    for take in "abcd":
        call(eves, "POST", "/admin/tags", {"values[name]": f"{RUN} m\u00ednt {number} {take}"})
        name = f"{RUN} mint {number} {take}"
        at_once(8, lambda which: call(eves, "POST", "/admin/tags", {"values[name]": name}))
        key = hashlib.sha256(name.encode()).hexdigest()
        made = sql(f"select tag_id from content_terms where kind = 'content_tag' and name_key = '{key}'")
        expect(scenario, "the tags made", len(made), 1)


def categories_moved_under_each_other(number):
    """Categories moved under each other at the same moment, in the shapes the pages are: a pair, a ring of
    three, and two lines of five of which each top goes under the other's bottom. Every change of the tree
    holds the default category's row, so they are made one after another and each is judged by the tree the
    one before it left: no loop, no line of more than ten, and no deadlock for the server to break."""
    scenario = "categories moved under each other at the same moment"
    eves = login("editor@example.test")
    call(eves, "POST", "/admin/posts", fields(f"{RUN} for the default {number}"))
    before = deadlocks()
    made = 0
    for take in range(3):
        for size in (2, 3):
            names = [f"{RUN} ring {number} {take} {size} {place}" for place in range(size)]
            ring = [category(eves, name) for name in names]
            answers = at_once(size, lambda which: a_move(eves, ring[which], names[which], ring[(which + 1) % size]))
            expect(scenario, f"the answers to {size} moves", sorted(status for status, _ in answers), [302] * size)
            under = parents()
            moved = sum(1 for term in ring if under[term])
            made += moved
            # One after another, all but the one that would close the ring.
            expect(scenario, f"how many of the {size} moves were made", moved, size - 1)
            a_tree(scenario)
    lines = []
    for which in range(2):
        line = []
        for level in range(5):
            line.append(category(eves, f"{RUN} deep {number} {which} {level}", line[-1] if line else None))
        lines.append(line)
    answers = at_once(2, lambda which: a_move(eves, lines[which][0], f"{RUN} deep {number} {which} 0",
                                              lines[1 - which][4]))
    expect(scenario, "the answers to the two deep moves", sorted(status for status, _ in answers), [302, 302])
    under = parents()
    expect(scenario, "one of the two is made", sum(1 for line in lines if under[line[0]]), 1)
    a_tree(scenario)
    expect(scenario, "transactions the server ended to break a deadlock", deadlocks() - before, 0)
    return made


def categories_added_with_one_name_at_once(number):
    """Eight people add a category of one name at the same moment: one is made, and the others are told. Both
    lead back to the list the form stands beside, so each person's own session says which of the two it was."""
    scenario = "one category added eight times at once"
    eves = [login("editor@example.test") for _ in range(8)]
    name = f"{RUN} once {number}"
    answers = at_once(8, lambda which: call(eves[which], "POST", CATEGORIES, {"values[name]": name}))
    expect(scenario, "the answers", [status for status, location in answers if location.endswith(CATEGORIES)], [302] * 8)
    refused = [page for page in (inertia(eve, CATEGORIES) for eve in eves) if page["errors"]]
    expect(scenario, "what those who are refused are told of", [sorted(page["errors"]) for page in refused], [["name"]] * 7)
    expect(scenario, "the rows", int(one(
        f"select count(*) from content_terms where kind = 'content_category' and slug like '{as_slug(name)}%'")), 1)


def a_category_added_from_a_posts_form_eight_times_at_once(number):
    """The box on a post's form sends one category eight times at the same moment, in one person's session, and
    two people's list forms send it too. One is made, whichever way it came, and each script is told by its status."""
    scenario = "one category added from a post's form eight times at once"
    eves = login("editor@example.test")
    beside = [login("editor@example.test") for _ in range(2)]
    name = f"{RUN} box {number}"
    form = {"values[name]": name}
    # Each answer with who sent it: they come back in the order they were given.
    answers = at_once(10, lambda which: (which < 8, call(eves, "POST", CATEGORIES, form, "application/json") if which < 8
                                         else call(beside[which - 8], "POST", CATEGORIES, form)))
    scripts = [status for script, (status, _) in answers if script]
    made = [not inertia(person, CATEGORIES)["errors"] for person in beside]
    expect(scenario, "the forms' answers", [status for script, (status, _) in answers if not script], [302] * 2)
    expect(scenario, "how many were told that it is made", scripts.count(201) + sum(made), 1)
    expect(scenario, "what the other scripts were told", [status for status in scripts if status != 201],
           [422] * (8 - scripts.count(201)))
    expect(scenario, "the rows", int(one(
        f"select count(*) from content_terms where kind = 'content_category' and slug like '{as_slug(name)}%'")), 1)
    a_tree(scenario)


FILERS = 6
# How many posts are under a category that is deleted: more than one change files.
CROWD = 220


def a_category_deleted_while_posts_are_put_under_it(number):
    """Six posts put under a category, or taken from it, while the category is deleted, each request over and
    over; and posts under it deleted for good in the same moments. When all has ended every post is under a
    category, none is under one that is gone, and nothing says that a post that is gone was under any."""
    scenario = "a category deleted while posts are put under it"
    eves = login("editor@example.test")
    call(eves, "POST", "/admin/posts", fields(f"{RUN} for the default {number}"))
    statuses = []
    for take in range(3):
        name = f"{RUN} doomed {number} {take}"
        doomed = category(eves, name)
        child = category(eves, f"{name} child", doomed)
        stays = category(eves, f"{name} stays")
        titles = [f"{RUN} filed {number} {take} {which}" for which in range(FILERS + 2)]
        posts = [add(eves, title, categories=str(doomed)) for title in titles]
        call(eves, "POST", "/admin/posts/bulk", {"action": "trash", "ids[]": [str(post) for post in posts[FILERS:]]})
        tagged = f"{RUN} busy {number}"

        def one_of_them(which):
            answered = []
            if which == FILERS:
                time.sleep(random.random() * 0.05)
                answered.append(call(eves, "POST", f"{CATEGORIES}/bulk",
                                     {"action": "delete", "ids[]": [str(doomed), str(stays)][:1 + take % 2]}))
            elif which == FILERS + 1:
                time.sleep(random.random() * 0.05)
                answered.append(call(eves, "POST", "/admin/posts/bulk", {
                    "action": "delete", "ids[]": [str(post) for post in posts[FILERS:]]}))
            else:
                for under in ([doomed, stays], [stays], [doomed], [child, doomed], []):
                    answered.append(call(eves, "PUT", f"/admin/posts/{posts[which]}/edit", fields(
                        titles[which], categories=",".join(str(term) for term in under),
                        tags=random.choice(["", tagged, f"{tagged}, {tagged} too"]))))
            statuses.extend(status for status, _ in answered)

        at_once(FILERS + 2, one_of_them)
        there = set(parents())
        expect(scenario, "the category is gone", doomed in there, False)
        expect(scenario, "its child is at the top", parents().get(child), 0)
        for post in posts[:FILERS]:
            under, _ = filed(post)
            expect(scenario, f"a post is under a category that is there ({under})", bool(under) and under <= there, True)
        expect(scenario, "the posts deleted for good", [row(post) for post in posts[FILERS:]], [None, None])
        # A save that lost its category on the way is told so, and one more save files the post.
        expect(scenario, "the last word of each post", {status for status in statuses}, {302})
    expect(scenario, "links of posts that are gone", one(
        "select count(*) from taggables where taggable_type = 'content_entry' and not exists "
        f"(select 1 from {TABLE} where {TABLE}.id = taggables.taggable_id)"), "0")
    a_tree(scenario)


def a_category_of_many_posts_deleted_while_others_save(number):
    """A category is deleted that is the only one of more posts than one change files. The rest are filed once
    the deletion is answered, fifty at a time; meanwhile some of them are put under another category, and a
    dozen posts are added that need the default one. Nobody waits long, no request fails, and in the end every
    post is under one category that is there. Whoever chose one has theirs, or is told that the form is out of
    date, where the deletion came first. Saved once more, the post has it."""
    scenario = "a category of many posts deleted while others save"
    eves = login("editor@example.test")
    call(eves, "POST", "/admin/posts", fields(f"{RUN} for the default {number}"))
    doomed = category(eves, f"{RUN} crowd {number}")
    chosen = category(eves, f"{RUN} chosen {number}")
    title = f"{RUN} crowd {number}"
    planted(title, CROWD, PEOPLE["editor@example.test"])
    sql(f"insert into taggables (tag_id, taggable_type, taggable_id) select {doomed}, 'content_entry', id "
        f"from {TABLE} where title like '{title} %'")
    posts = sorted(posts_named(f"{title} %"))
    expect(scenario, "the posts under it", len(posts), CROWD)
    theirs = {post: login("editor@example.test") for post in posts[60::25]}
    # Looked up before anything is sent: a save that asked first would come when the deletion has long ended.
    names = {post: one(f"select title from {TABLE} where id = {post}") for post in theirs}
    saved = lambda post: call(theirs[post], "PUT", f"/admin/posts/{post}/edit", fields(names[post], categories=str(chosen)))
    took = {}

    def one_of_them(which):
        began = time.monotonic()
        if which == 0:
            answer = call(eves, "POST", f"{CATEGORIES}/bulk", {"action": "delete", "ids[]": str(doomed)})
        elif which <= len(theirs):
            time.sleep(random.random() * 0.05)
            answer = saved(list(theirs)[which - 1])
        else:
            time.sleep(random.random())
            answer = call(eves, "POST", "/admin/posts", fields(f"{RUN} beside a crowd {number} {which}"))
        took[which] = time.monotonic() - began
        return answer[0]

    answers = at_once(len(theirs) + 13, one_of_them)
    expect(scenario, "the answers", answers, [302] * len(answers))
    expect(scenario, "the category is gone", doomed in parents(), False)
    until = time.monotonic() + 60
    while one(WITHOUT_A_CATEGORY) != "0" and time.monotonic() < until:
        time.sleep(0.2)
    expect(scenario, "posts without a category in the end", one(WITHOUT_A_CATEGORY), "0")
    default = default_categories()[0]
    notice = lambda post: (inertia(theirs[post], f"/admin/posts/{post}/edit")["admin"]["notice"] or {}).get("kind")
    told = {post for post in theirs if notice(post) == "error"}
    for post in posts:
        expect(scenario, f"what a post is under ({'its person was told' if post in told else 'nobody was told'})",
               filed(post)[0], {chosen if post in theirs and post not in told else default})
    for post in told:
        expect(scenario, "the answer to the second save", saved(post)[0], 302)
        expect(scenario, "what the post is under then", (notice(post), filed(post)[0]), ("success", {chosen}))
    a_tree(scenario)
    return max(took.values())


def a_post_filed_while_the_default_waits_for_it_keeps_its_own(number):
    """The rest of a deleted category's posts are being filed, and one of them is held by a save that puts it
    under another category. The filing waits for the row, asks again who has none, and leaves that one."""
    scenario = "a post filed while the default category waits for it"
    eves = login("editor@example.test")
    call(eves, "POST", "/admin/posts", fields(f"{RUN} for the default {number}"))
    doomed = category(eves, f"{RUN} left {number}")
    chosen = category(eves, f"{RUN} taken {number}")
    title = f"{RUN} left {number}"
    posts = planted(title, 60, PEOPLE["editor@example.test"])
    sql(f"insert into taggables (tag_id, taggable_type, taggable_id) select {doomed}, 'content_entry', id "
        f"from {TABLE} where title like '{title} %'")
    holder = Holder().take(posts[5])
    answer = call(eves, "POST", f"{CATEGORIES}/bulk", {"action": "delete", "ids[]": str(doomed)})
    expect(scenario, "the deletion waits for no post", answer[0], 302)
    once_one_waits()
    holder.let_go(f"insert into taggables (tag_id, taggable_type, taggable_id) values ({chosen}, 'content_entry', {posts[5]})")
    default = {default_categories()[0]}
    until = time.monotonic() + 30
    while any(not filed(post)[0] for post in posts) and time.monotonic() < until:
        time.sleep(0.2)
    expect(scenario, "what the posts are under", [post for post in posts if filed(post)[0] != default], [posts[5]])
    expect(scenario, "what that one is under", filed(posts[5])[0], {chosen})


def a_filing_whose_default_goes_meanwhile_takes_another(number):
    """The rest of a deleted category's posts wait for the default category, which something else holds and then makes a
    tag of its own. Whoever files them asks again behind the row, and puts them under another."""
    scenario = "a filing whose default category goes meanwhile"
    eves = login("editor@example.test")
    call(eves, "POST", "/admin/posts", fields(f"{RUN} for the default {number}"))
    doomed = category(eves, f"{RUN} going {number}")
    title = f"{RUN} going {number}"
    posts = planted(title, 60, PEOPLE["editor@example.test"])
    sql(f"insert into taggables (tag_id, taggable_type, taggable_id) select {doomed}, 'content_entry', id "
        f"from {TABLE} where title like '{title} %'")
    before = default_categories()[0]
    holder = Holder().take(before, "tags")
    answer = call(eves, "POST", f"{CATEGORIES}/bulk", {"action": "delete", "ids[]": str(doomed)})
    expect(scenario, "the deletion waits for no default category", answer[0], 302)
    once_one_waits()
    holder.let_go(f"update tags set type = 'animal' where id = {before}")
    until = time.monotonic() + 30
    while any(not filed(post)[0] for post in posts) and time.monotonic() < until:
        time.sleep(0.2)
    now = default_categories()
    expect(scenario, "the default categories", len(now), 1)
    expect(scenario, "whether it is another", now[0] != before, True)
    expect(scenario, "what the posts are under", {frozenset(filed(post)[0]) for post in posts}, {frozenset(now)})
    expect(scenario, "posts under what is none any more",
           one(f"select count(*) from taggables where tag_id = {before} and taggable_id in ({', '.join(map(str, posts))})"), "0")


def a_default_that_goes_as_it_is_taken_for_one(number):
    """No category is the default one, and one is there under its slug: the next post without a category makes it the
    default one, while something else deletes it. The save asks again, and makes another."""
    scenario = "a default category that goes as it is taken for one"
    cys = login("contributor@example.test")
    call(cys, "POST", "/admin/posts", fields(f"{RUN} for the default {number}"))
    before = default_categories()[0]
    sql("update content_terms set default_of = null where default_of is not null")
    sql("update content_terms set slug = concat('was-', tag_id) where kind = 'content_category' and slug = 'uncategorized'")
    sql(f"update content_terms set slug = 'uncategorized' where tag_id = {before}")
    holder = Holder().take(before, "tags")
    title = f"{RUN} needs one {number}"
    with concurrent.futures.ThreadPoolExecutor(1) as pool:
        added = pool.submit(call, cys, "POST", "/admin/posts", fields(title))
        once_one_waits()
        holder.let_go(f"delete from tags where id = {before}")
        expect(scenario, "the post's answer", added.result()[0], 302)
    now = default_categories()
    expect(scenario, "whether there is another", len(now) == 1 and now[0] != before, True)
    expect(scenario, "what the post is under", filed(posts_named(title)[0])[0], set(now))


def a_post_is_saved_while_a_category_is_deleted_slowly(number):
    """A category is deleted, and the deletion is kept waiting: by a category under it, before it has put any post
    under another, and by a post that has another category too, after it has put the one that had none under the
    default one. Posts that need the default category are saved meanwhile: a deletion holds it only once it gives it
    a post, and then with everybody else who does."""
    eves, cys = login("editor@example.test"), login("contributor@example.test")
    call(eves, "POST", "/admin/posts", fields(f"{RUN} for the default {number}"))
    for gives in (False, True):
        scenario = f"a post saved while a category {'of a post ' if gives else ''}is deleted slowly"
        name = f"{RUN} slowly {number} {gives}"
        doomed = category(eves, name)
        child = category(eves, f"{name} under", doomed)
        holder = Holder()
        if gives:
            alone, both = (add(eves, f"{name} {which}") for which in ("alone", "both"))
            sql(f"delete from taggables where taggable_type = 'content_entry' and taggable_id in ({alone}, {both})")
            sql(f"insert into taggables (tag_id, taggable_type, taggable_id) values ({doomed}, 'content_entry', {alone}), "
                f"({doomed}, 'content_entry', {both}), ({child}, 'content_entry', {both})")
            held = holder.run(f"select tag_id from taggables where tag_id = {doomed} and taggable_id = {both} for update")
            assert held == [str(doomed)], f"the session did not take the link of {both}: {held}"
        else:
            held = holder.run(f"select tag_id from content_terms where tag_id = {child} for update")
            assert held == [str(child)], f"the session did not take the row of {child}: {held}"
        with concurrent.futures.ThreadPoolExecutor(1) as pool:
            deletion = pool.submit(call, eves, "POST", f"{CATEGORIES}/bulk", {"action": "delete", "ids[]": str(doomed)})
            once_one_waits()
            began = time.monotonic()
            answer = call(cys, "POST", "/admin/posts", fields(f"{name} beside"))
            took = time.monotonic() - began
            expect(scenario, "whether the deletion still waits", deletion.done(), False)
            holder.let_go()
            expect(scenario, "the deletion", deletion.result()[0], 302)
        expect(scenario, "the post's answer", answer[0], 302)
        expect(scenario, "whether the post waited", took >= 2, False)
        if gives:
            expect(scenario, "what the post that had no other is under", filed(alone)[0], set(default_categories()))
            expect(scenario, "what the other is under", filed(both)[0], {child})
        a_tree(scenario)


def a_tag_deleted_while_a_post_is_added_with_it(number):
    """On a site that has no default category yet, a post is added with one tag, and the tag is deleted while
    the add waits for it. The add runs again, makes the tag anew and is kept."""
    scenario = "a tag deleted while a site's first post is added with it"
    eves = login("editor@example.test")
    name = f"{RUN} fleeting {number}"
    call(eves, "POST", "/admin/tags", {"values[name]": name})
    slug = as_slug(name)
    tag = int(one(f"select tag_id from content_terms where slug = '{slug}'"))
    # As on a site that has never needed one.
    sql("delete from tags where id in (select tag_id from content_terms where default_of = 'content_category')")
    title = f"{RUN} with a tag {number}"
    (status, location), waited = answered_after(
        Holder().take(tag, "tags"),
        lambda: call(eves, "POST", "/admin/posts", fields(title, tags=name)),
        f"delete from tags where id = {tag}")
    expect(scenario, "the add waited", waited, True)
    expect(scenario, "its answer", is_added(status, location), True)
    entry = posts_named(title)
    expect(scenario, "the post is there", len(entry), 1)
    made = [int(term) for term in sql(f"select tag_id from content_terms where slug = '{slug}'")]
    expect(scenario, "what it is under", filed(entry[0]) if entry else None, (set(default_categories()), set(made)))


def changes_of_the_tree_beside_each_other(number):
    """Four people add, move and delete categories of one tree at the same moment, for a while. Every answer
    is the screen's own; and the tree that is left is a tree."""
    scenario = "categories added, moved and deleted at once"
    eves = login("editor@example.test")
    names = [f"{RUN} wood {number} {which}" for which in range(8)]
    wood = []
    for name in names:
        wood.append(category(eves, name, wood[-1] if wood and len(wood) < 5 else None))
    statuses = []

    def one_person(which):
        # Its own order of the same things for every person and round, and the same one each time it is run.
        order = random.Random(number * 100 + which)
        for step in range(8):
            at = order.randrange(8)
            act = order.random()
            if act < 0.5:
                answer = a_move(eves, wood[at], names[at], order.choice(wood))
            elif act < 0.8:
                answer = call(eves, "POST", CATEGORIES, {
                    "values[name]": f"{RUN} wood {number} {which} {step}", "values[parent]": str(order.choice(wood))})
            else:
                answer = call(eves, "POST", f"{CATEGORIES}/bulk",
                              {"action": "delete", "ids[]": [str(term) for term in order.sample(wood, 2)]})
            # 404 is a category that another has deleted by then.
            statuses.append(answer[0])

    at_once(4, one_person)
    expect(scenario, "answers that are none of the screen's", [status for status in statuses if status not in (302, 404)], [])
    a_tree(scenario)


def the_right_to_categories_lost_while_a_change_waits(number):
    """An editor's deletion of a category waits for the category's row, and the editor's role loses the
    capability meanwhile. The deletion asks again once it holds the row, and is refused."""
    scenario = "the right to categories taken away while a deletion waits"
    eves = login("editor@example.test")
    kept = category(eves, f"{RUN} kept {number}")
    link = ("role_id = (select id from roles where name = 'editor') and permission_id = "
            "(select id from permissions where name = 'manage_categories')")
    taken = f"delete from role_has_permissions where {link}"
    (status, _), waited = answered_after(
        Holder().take(kept, "tags"),
        lambda: call(eves, "POST", f"{CATEGORIES}/bulk", {"action": "delete", "ids[]": [str(kept)]}), taken)
    sql("insert into role_has_permissions (role_id, permission_id) select roles.id, permissions.id "
        "from roles, permissions where roles.name = 'editor' and permissions.name = 'manage_categories'")
    expect(scenario, "the deletion waited for the row", waited, True)
    expect(scenario, "its answer", status, 403)
    expect(scenario, "the category is there", kept in parents(), True)


def a_category_deleted_while_a_save_waits_for_it(number):
    """A post is saved with its categories changed while something else deletes one it has and files it anew.
    The save waits, finds that, and saves nothing: the form it came from is out of date."""
    scenario = "a post's category deleted while its save waits"
    eves = login("editor@example.test")
    title = f"{RUN} waits {number}"
    going, coming = category(eves, f"{RUN} going {number}"), category(eves, f"{RUN} coming {number}")
    default = default_categories()[0]
    entry = add(eves, title, categories=str(going))
    (status, location), waited = answered_after(
        Holder().take(going, "tags"),
        lambda: call(eves, "PUT", f"/admin/posts/{entry}/edit", fields(f"{title} late", categories=str(coming))),
        f"insert into taggables (tag_id, taggable_type, taggable_id) values ({default}, 'content_entry', {entry}); "
        f"delete from tags where id = {going}")
    expect(scenario, "the save waited for the category", waited, True)
    expect(scenario, "its answer", (status, location.endswith(f"/admin/posts/{entry}/edit")), (302, True))
    expect(scenario, "the post is as the deletion left it", (row(entry)[0], filed(entry)[0]), (title, {default}))

    # The one it is left under is deleted while a save takes the other off. The deletion finds a post with two
    # and gives it no other: a save that didn't wait for the one that stays would leave the post under none.
    title = f"{RUN} keeps {number}"
    off, stays = category(eves, f"{RUN} off {number}"), category(eves, f"{RUN} stays {number}")
    entry = add(eves, title, categories=f"{off},{stays}")
    (status, location), waited = answered_after(
        Holder().take(stays, "tags"),
        lambda: call(eves, "PUT", f"/admin/posts/{entry}/edit", fields(f"{title} late", categories=str(stays))),
        f"delete from tags where id = {stays}")
    expect(scenario, "the save waited for the category that stays", waited, True)
    expect(scenario, "its answer too", (status, location.endswith(f"/admin/posts/{entry}/edit")), (302, True))
    expect(scenario, "the post is under the other", (row(entry)[0], filed(entry)[0]), (title, {off}))

    # A post is deleted for good while its category is deleted, which would file it under the default one.
    title = f"{RUN} leaves {number}"
    last = category(eves, f"{RUN} last of it {number}")
    entry = add(eves, title, categories=str(last))
    call(eves, "POST", "/admin/posts/bulk", {"action": "trash", "ids[]": [str(entry)]})
    (status, _), waited = answered_after(
        Holder().take(last, "tags"),
        lambda: call(eves, "POST", "/admin/posts/bulk", {"action": "delete", "ids[]": [str(entry)]}),
        f"insert into taggables (tag_id, taggable_type, taggable_id) values ({default}, 'content_entry', {entry}); "
        f"delete from tags where id = {last}")
    expect(scenario, "the deletion of the post waited", waited, True)
    expect(scenario, "the post is gone", (status, row(entry)), (302, None))
    expect(scenario, "and nothing says it was under any", filed(entry), (set(), set()))


def a_term_or_a_post_filed_anew_while_its_save_waits(number):
    """The save of a category's form waits for its row, and so does that of a post's, while something else
    changes what the form showed: the category's description, and what the post is filed under. The admin
    looked at both before they waited; the save looks again behind the row, and saves nothing."""
    scenario = "a category changed, and a post filed anew, while their saves wait"
    eves = login("editor@example.test")
    name = f"{RUN} described {number}"
    described = category(eves, name)
    edit = f"{CATEGORIES}/{described}/edit"
    form = {"values[name]": f"{name} late", "values[slug]": as_slug(name), "seen": inertia(eves, edit)["seen"]}
    (status, location), waited = answered_after(
        Holder().take(described, "tags"), lambda: call(eves, "PUT", edit, form),
        f"update content_terms set description = 'By someone else' where tag_id = {described}")
    expect(scenario, "the save of the category waited", waited, True)
    expect(scenario, "its answer", (status, location.endswith(edit)), (302, True))
    expect(scenario, "what the person is told", (inertia(eves, edit)["admin"]["notice"] or {}).get("kind"), "error")
    expect(scenario, "the category's name", inertia(eves, edit)["values"]["name"], name)

    title = f"{RUN} filed anew {number}"
    entry = add(eves, title)
    edit = f"/admin/posts/{entry}/edit"
    form = fields(f"{title} late", categories=str(default_categories()[0]))
    form["seen"] = inertia(eves, edit)["seen"]
    (status, location), waited = answered_after(
        Holder().take(entry), lambda: call(eves, "PUT", edit, form),
        f"insert into taggables (tag_id, taggable_type, taggable_id) values ({described}, 'content_entry', {entry})")
    expect(scenario, "the save of the post waited", waited, True)
    expect(scenario, "its answer", (status, location.endswith(edit)), (302, True))
    expect(scenario, "what the person is told", (inertia(eves, edit)["admin"]["notice"] or {}).get("kind"), "error")
    expect(scenario, "the post", (row(entry)[0], filed(entry)[0]), (title, {described, default_categories()[0]}))


def a_post_is_filed_beside_what_it_does_not_name(number):
    """While another session holds the rows of a category and of a tag, posts are saved and added under other
    ones, a category elsewhere is changed and another tag deleted: none of them waits. MySQL and MariaDB hold
    every row a statement passes on its way to those it names, so this shows that each goes by the key."""
    scenario = "posts filed while another category and tag are held"
    eves = login("editor@example.test")
    call(eves, "POST", "/admin/posts", fields(f"{RUN} for the default {number}"))
    # The held ones are made between the others, so that neither end of the table hides them.
    first = category(eves, f"{RUN} first {number}")
    held = category(eves, f"{RUN} held {number}")
    names = [f"{RUN} {word} tag {number}" for word in ("first", "held", "last")]
    for name in names:
        call(eves, "POST", "/admin/tags", {"values[name]": name})
    tags = [int(one(f"select tag_id from content_terms where slug = '{as_slug(name)}'")) for name in names]
    last = category(eves, f"{RUN} last {number}", first)
    entry = add(eves, f"{RUN} beside {number}", categories=str(first), tags=names[0])
    holder = Holder().take(held, "tags").take(tags[1], "tags")
    holder.run(f"select tag_id from content_terms where tag_id in ({held}, {tags[1]}) for update")
    answers, still_held = answered_while(holder, lambda: [
        call(eves, "PUT", f"/admin/posts/{entry}/edit", fields(
            f"{RUN} beside {number}", categories=f"{first},{last}", tags=f"{names[2]}, {RUN} newest {number}")),
        call(eves, "POST", "/admin/posts", fields(f"{RUN} beside too {number}", categories=str(last))),
        a_move(eves, last, f"{RUN} last {number}", None),
        call(eves, "POST", "/admin/tags/bulk", {"action": "delete", "ids[]": [str(tags[0])]}),
        call(eves, "POST", f"{CATEGORIES}/bulk", {"action": "delete", "ids[]": [str(first)]}),
    ], 10)
    expect(scenario, "the answers", [status for status, _ in answers], [302] * 5)
    expect(scenario, "all were answered while the rows were still held", still_held, True)
    expect(scenario, "what the post is under", filed(entry)[0], {last})
    expect(scenario, "how many tags it has", len(filed(entry)[1]), 2)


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


# The types of content that the example site's own package adds, all three at /docs: chapters, which stand under each other,
# questions, which stand alone, and functions, of which a program writes.
CHAPTERS, QUESTIONS, FUNCTIONS = "docs", "faqs", "functions"


def slug_of(title):
    return title.lower().replace(" ", "-")


def chapter(eves, title, parent=None, status="publish", **more):
    return add(eves, title, status, CHAPTERS, parent=str(parent or ""), **more)


def handbook():
    """This run's chapters as the table has them now, by their keys: the slug, what the public finds one by, what it stands under,
    its status and its title."""
    lines = sql(f"select concat(id, '|', slug, '|', coalesce(public_slug, ''), '|', coalesce(parent_id, 0), '|', status, '|', title) "
                f"from {TABLE} where type = '{CHAPTERS}' and title like '{RUN} %'")
    read = (line.split("|", 5) for line in lines)
    return {int(entry): (slug, public, int(parent), status, title) for entry, slug, public, parent, status, title in read}


def path_of(entry, book=None):
    """The chapter's path, from the top down. What is above it has to be there."""
    book = book or handbook()
    parts = []
    while entry and len(parts) < 20:
        slug, _, entry, _, _ = book[entry]
        parts.insert(0, slug)
    return "/".join(parts)


def seen(path):
    """What a visitor is answered at `path` of the documentation, and where they are sent."""
    return call(client(), "GET", f"/docs/{path}")


def followed(path):
    """The answer at the end of the way, and the path that it is at."""
    at = f"/docs/{path}"
    for _ in range(4):
        status, location = call(client(), "GET", at)
        if status != 302:
            return status, at.removeprefix("/docs/")
        at = location.removeprefix(BASE)
    return "sent round and round", at


def expect_chapters_in_their_places(scenario, name):
    """Whatever happened: a chapter stands under one that is there, what the public finds it by says under which, and a visitor reads
    it at its path."""
    book = handbook()
    for entry, (slug, public, parent, status, title) in book.items():
        if not title.startswith(name):
            continue
        expect(scenario, f"{title} stands under one that is there", parent == 0 or parent in book, True)
        if status != "publish" or not (parent == 0 or parent in book):
            continue
        expect(scenario, f"what the public finds {title} by", public, f"{parent}/{slug}" if parent else slug)
        expect(scenario, f"a visitor at the path of {title}", seen(path_of(entry, book))[0], 200)


def chapters_of_one_name_at_once(number):
    """Six chapters of one title published under each of two others, all twelve at the same moment. Under each of the two
    the names are held apart, and nowhere else: every one that is added has its own there. One that lost its name in the same
    instant is told so and adds nothing; none fails."""
    scenario = "chapters of one title at once"
    eves = login("editor@example.test")
    parents = [chapter(eves, f"{RUN} shelf {number} {which}") for which in range(2)]
    title = f"{RUN} twin {number}"
    answers = at_once(12, lambda which: call(eves, "POST", f"/admin/{CHAPTERS}",
                                             fields(title, "publish", parent=str(parents[which % 2]))))
    added = sum(1 for status, location in answers if is_added(status, location, CHAPTERS))
    told = sum(1 for status, location in answers if status == 302 and location.endswith(f"/admin/{CHAPTERS}/new"))
    expect(scenario, "every answer is an add or a message", added + told, 12)
    twins = [(slug, parent) for slug, _, parent, _, its in handbook().values() if its == title]
    expect(scenario, "the rows are the adds that were answered", len(twins), added)
    expect(scenario, "each has a name of its own under its parent", len(set(twins)), len(twins))
    for parent in parents:
        expect(scenario, "one under each has the name as it is", (slug_of(title), parent) in twins, True)
    expect_chapters_in_their_places(scenario, title)


def chapters_moved_under_each_other(number):
    """What holds for pages that are moved under each other at the same moment holds for chapters, whose names are bound to where
    they stand."""
    made = pages_moved_under_each_other(number, CHAPTERS)
    expect_chapters_in_their_places("chapters moved under each other at the same moment", f"{RUN} ring {number}")
    return made


def a_chapter_moved_to_where_its_name_is_taken(number):
    """Two chapters of one name, each under another one, move under a third in the same moment in which one of that name is added
    there. Each that is there afterwards has a name of its own."""
    scenario = "a chapter moved to where its name is being taken"
    eves = login("editor@example.test")
    for take in range(MOVES_AT_ONCE):
        name = f"{RUN} move {number} {take}"
        same = f"{name} same"
        here, there, aside = (chapter(eves, f"{name} {which}") for which in ("here", "there", "aside"))
        moved = [chapter(eves, f"{same} {which}", shelf, slug=slug_of(same)) for which, shelf in enumerate((here, aside))]
        answers = at_once(3, lambda which: (
            call(eves, "POST", f"/admin/{CHAPTERS}", fields(same, "publish", parent=str(there))) if which == 2 else
            call(eves, "PUT", f"/admin/{CHAPTERS}/{moved[which]}/edit",
                 fields(f"{same} {which}", "publish", parent=str(there), slug=slug_of(same)))))
        expect(scenario, "the answers", [status for status, _ in answers], [302] * 3)
        names = [slug for slug, _, parent, _, title in handbook().values() if parent == there]
        expect(scenario, "the names that are there", len(set(names)), len(names))
        expect(scenario, "one of them has the name as it is", slug_of(same) in names, True)
        expect_chapters_in_their_places(scenario, name)


def people_at_every_level_of_one_branch(number):
    """Three people in the same moment: one renames the chapter at the top, one moves the one in the middle under another, and one
    renames the one at the bottom. Nobody undoes what somebody else did, the server ends no transaction, and the address that the
    bottom one had leads to where it is now, with another name at each of its parts."""
    scenario = "people at every level of one branch"
    eves = login("editor@example.test")
    before = deadlocks()
    for take in range(MOVES_AT_ONCE):
        name = f"{RUN} branch {number} {take}"
        top = chapter(eves, f"{name} top")
        middle = chapter(eves, f"{name} middle", top)
        bottom = chapter(eves, f"{name} bottom", middle)
        other = chapter(eves, f"{name} other")
        was, slug = path_of(bottom), slug_of(name)
        expect(scenario, "a visitor before", seen(was)[0], 200)
        answers = at_once(3, lambda which: call(eves, "PUT", f"/admin/{CHAPTERS}/{(top, middle, bottom)[which]}/edit", (
            fields(f"{name} top", "publish", slug=f"{slug}-new-top", parent=""),
            fields(f"{name} middle", "publish", slug=f"{slug}-middle", parent=str(other)),
            fields(f"{name} bottom", "publish", slug=f"{slug}-new-bottom", parent=str(middle)),
        )[which]))
        expect(scenario, "the answers", [status for status, _ in answers], [302] * 3)
        is_at = f"{slug}-other/{slug}-middle/{slug}-new-bottom"
        expect(scenario, "where the bottom one is", path_of(bottom), is_at)
        expect(scenario, "a visitor at the address it had", followed(was), (200, is_at))
        expect(scenario, "a visitor at the address the top one had", followed(f"{slug}-top"), (200, f"{slug}-new-top"))
        expect_chapters_in_their_places(scenario, name)
    expect(scenario, "transactions the server ended to break a deadlock", deadlocks() - before, 0)


def a_chapter_published_while_the_one_above_it_changes(number):
    """A chapter's publishing waits while the one above it is taken back to a draft, goes to the Trash, or is planned for later. The
    chapter is published, and no visitor finds it: nothing says that there is one. Its form names the one above and says what is the
    matter. Once that one is public again the chapter is read at its path, and nobody had to save it again."""
    scenario = "a chapter published while the one above it changes"
    eves = login("editor@example.test")
    later = "now() at time zone 'utc' + interval '9 days'" if POSTGRES else "utc_timestamp(6) + interval 9 day"
    for what, change in (("is a draft", "status = 'draft', public_slug = null"),
                         ("is in the Trash", "status = 'trash', trashed_status = 'publish', public_slug = null"),
                         ("is scheduled for later", f"published_at = {later}")):
        name = f"{RUN} above {number} {what[3:]}"
        title = f"{name} child"
        top = chapter(eves, name)
        child = chapter(eves, title, top, "draft")
        publish = lambda: call(eves, "PUT", f"/admin/{CHAPTERS}/{child}/edit", fields(title, "publish", parent=str(top)))
        answer, waited = answered_after(Holder().take(child), publish, f"update {TABLE} set {change} where id = {top}")
        expect(scenario, "the publishing waited", waited, True)
        expect(scenario, "its answer, and the chapter", (answer[0], row(child)), (302, (title, "publish", top)))
        path = f"{slug_of(name)}/{slug_of(title)}"
        expect(scenario, f"a visitor while the one above {what}", seen(path), (404, ""))
        form = json.dumps(inertia(eves, f"/admin/{CHAPTERS}/{child}/edit")["fields"], ensure_ascii=False)
        expect(scenario, f"whether its form says that the one above {what}", f"“{name}” {what}" in form, True)
        sql(f"update {TABLE} set status = 'publish', trashed_status = null, public_slug = slug, published_at = created_at "
            f"where id = {top}")
        expect(scenario, "a visitor once it is public again", seen(path)[0], 200)


def a_chapter_deleted_while_others_go_under_it(number):
    """A chapter is deleted for good in the same moment in which one is added under it, one moves there, and one that stands there is
    published. Whoever comes second is told that it is gone, or is handed up with the others: nobody is left under a chapter that
    isn't there.

    One that a program deletes past the admin, while an add waits for it, has none added under it either."""
    scenario = "a chapter deleted while others go under it"
    eves = login("editor@example.test")
    for take in range(MOVES_AT_ONCE):
        name = f"{RUN} doomed {number} {take}"
        top = chapter(eves, f"{name} top")
        doomed = chapter(eves, f"{name} itself", top)
        child, mover = chapter(eves, f"{name} child", doomed, "draft"), chapter(eves, f"{name} mover", top)
        act = lambda action: call(eves, "POST", f"/admin/{CHAPTERS}/bulk", {"action": action, "ids[]": [str(doomed)]})
        save = lambda entry, title: call(eves, "PUT", f"/admin/{CHAPTERS}/{entry}/edit",
                                         fields(f"{name} {title}", "publish", parent=str(doomed)))
        answers = at_once(4, lambda which: (
            lambda: [act("trash"), act("delete")][-1],
            lambda: call(eves, "POST", f"/admin/{CHAPTERS}", fields(f"{name} new", "publish", parent=str(doomed))),
            lambda: save(mover, "mover"),
            lambda: save(child, "child"),
        )[which]())
        expect(scenario, "the answers", [status for status, _ in answers], [302] * 4)
        expect(scenario, "the chapter that was deleted", row(doomed), None)
        expect_chapters_in_their_places(scenario, name)
    title = f"{RUN} doomed {number} late"
    gone = chapter(eves, f"{title} parent")
    answer, waited = answered_after(
        Holder().take(gone), lambda: call(eves, "POST", f"/admin/{CHAPTERS}", fields(title, "publish", parent=str(gone))),
        f"delete from {TABLE} where id = {gone}")
    expect(scenario, "the add waited for its parent", waited, True)
    expect(scenario, "where it was sent", (answer[0], answer[1].rsplit("/admin/", 1)[-1]), (302, f"{CHAPTERS}/new"))
    expect(scenario, "chapters added under nothing", sql(f"select count(*) from {TABLE} where title = '{title}'"), ["0"])


# How many chapters stand under each of two that are deleted at once.
HANDED_UP = 12


def a_chapter_and_the_one_above_it_deleted_at_once(number):
    """A chapter and the one that it stands under are deleted for good in the same moment, by two requests. What stood under either
    goes up to the one above both, whichever is deleted first: nobody is left under a chapter that isn't there. The names under the two
    are the same, and each has its own where they meet."""
    scenario = "a chapter and the one above it deleted at once"
    eves = login("editor@example.test")
    before = deadlocks()
    for take in range(MOVES_AT_ONCE):
        name = f"{RUN} both {number} {take}"
        top = chapter(eves, f"{name} top")
        upper = chapter(eves, f"{name} upper", top)
        lower = chapter(eves, f"{name} lower", upper)
        children = []
        for above in (upper, lower):
            new = [entry for entry in planted(f"{name} child", HANDED_UP, PEOPLE["editor@example.test"], CHAPTERS)
                   if entry not in children]
            sql(f"update {TABLE} set status = 'publish', parent_id = {above}, public_slug = concat('{above}/', slug) "
                f"where id in ({', '.join(map(str, new))})")
            children += new
        act = lambda action, *ids: call(eves, "POST", f"/admin/{CHAPTERS}/bulk", {"action": action, "ids[]": [*map(str, ids)]})
        act("trash", upper, lower)
        answers = at_once(2, lambda which: act("delete", (upper, lower)[which]))
        expect(scenario, "the answers", [status for status, _ in answers], [302, 302])
        expect(scenario, "the two that were deleted", [row(upper), row(lower)], [None, None])
        book = handbook()
        expect(scenario, "where those are that stood under them", {book[child][2] for child in children}, {top})
        expect(scenario, "the names they have there", len({book[child][0] for child in children}), 2 * HANDED_UP)
        expect_chapters_in_their_places(scenario, name)
    expect(scenario, "transactions the server ended to break a deadlock", deadlocks() - before, 0)


def a_chapter_deleted_while_a_program_changes_what_is_above_it(number):
    """A chapter is deleted for good while a program is at the one above it, or at the chapter itself. The deletion waits for the program
    and goes by what it finds then: what stood under the chapter goes to the top where the one above is gone, and to where the chapter
    was put in the meantime."""
    eves = login("editor@example.test")
    for moved in (False, True):
        scenario = f"a chapter deleted while a program {'moves it' if moved else 'deletes the one above it'}"
        name = f"{RUN} above {number} {moved}"
        upper, aside = (chapter(eves, f"{name} {which}") for which in ("upper", "aside"))
        doomed = chapter(eves, f"{name} doomed", upper)
        child = chapter(eves, f"{name} child", doomed)
        act = lambda action: call(eves, "POST", f"/admin/{CHAPTERS}/bulk", {"action": action, "ids[]": [str(doomed)]})
        act("trash")
        (status, _), waited = answered_after(
            Holder().take(doomed if moved else upper), lambda: act("delete"),
            f"update {TABLE} set parent_id = {aside} where id = {doomed}" if moved else f"delete from {TABLE} where id = {upper}")
        expect(scenario, "the deletion waited for the program", waited, True)
        expect(scenario, "its answer", status, 302)
        expect(scenario, "the chapter that was deleted", row(doomed), None)
        expect(scenario, "where the one is that stood under it", handbook()[child][2], aside if moved else 0)
        expect_chapters_in_their_places(scenario, name)


def a_name_taken_as_it_is_handed_up(number):
    """A chapter is deleted for good, so the one under it goes up, in the same moment in which one up there is given its name and another
    is added with it. The deletion is made, each time. Whoever of the other two lost the name in that instant is told so, or has it with
    a number.

    And where a program takes the name while the deletion is on its way to it, the deletion waits for the program, begins again, and the
    one that goes up has the next number."""
    scenario = "a name taken as it is handed up"
    eves = login("editor@example.test")
    title = f"{RUN} heir {number} late"
    top = chapter(eves, f"{title} top")
    doomed = chapter(eves, f"{title} doomed", top)
    child = chapter(eves, f"{title} same", doomed)
    call(eves, "POST", f"/admin/{CHAPTERS}/bulk", {"action": "trash", "ids[]": [str(doomed)]})
    holder, same = Holder(), slug_of(f"{title} same")
    now = "now() at time zone 'utc'" if POSTGRES else "utc_timestamp(6)"
    holder.run(f"insert into {TABLE} (type, title, slug, public_slug, parent_id, body, excerpt, status, author_id, menu_order, "
               f"published_at, month, created_at, updated_at) values ('{CHAPTERS}', '{title} taker', '{same}', '{top}/{same}', {top}, "
               f"'', '', 'publish', {PEOPLE['editor@example.test']}, 0, {now}, 202701, {now}, {now})")
    assert not holder.failed, "the program's chapter was not written"
    (status, _), waited = answered_after(
        holder, lambda: call(eves, "POST", f"/admin/{CHAPTERS}/bulk", {"action": "delete", "ids[]": [str(doomed)]}))
    expect(scenario, "the deletion waited for who took the name", waited, True)
    expect(scenario, "its answer", status, 302)
    expect(scenario, "the chapter that was deleted", row(doomed), None)
    expect(scenario, "what the one is called that stood under it", handbook()[child][:3], (f"{same}-2", f"{top}/{same}-2", top))
    expect_chapters_in_their_places(scenario, title)
    for take in range(MOVES_AT_ONCE):
        name = f"{RUN} heir {number} {take}"
        same = f"{name} same"
        top = chapter(eves, f"{name} top")
        doomed, sibling = (chapter(eves, f"{name} {which}", top) for which in ("doomed", "sibling"))
        child = chapter(eves, same, doomed)
        act = lambda action: call(eves, "POST", f"/admin/{CHAPTERS}/bulk", {"action": action, "ids[]": [str(doomed)]})
        act("trash")
        answers = at_once(3, lambda which: (
            lambda: act("delete"),
            lambda: call(eves, "PUT", f"/admin/{CHAPTERS}/{sibling}/edit",
                         fields(f"{name} sibling", "publish", parent=str(top), slug=slug_of(same))),
            lambda: call(eves, "POST", f"/admin/{CHAPTERS}", fields(same, "publish", parent=str(top))),
        )[which]())
        expect(scenario, "the answers", [status for status, _ in answers], [302] * 3)
        expect(scenario, "the chapter that was deleted", row(doomed), None)
        book = handbook()
        expect(scenario, "where the one is that stood under it", book[child][2], top)
        names = [slug for slug, _, parent, _, _ in book.values() if parent == top]
        expect(scenario, "the names up there", len(set(names)), len(names))
        expect(scenario, "one of them has the name as it is", slug_of(same) in names, True)
        expect_chapters_in_their_places(scenario, name)


# Eight people who each add four chapters under one that somebody moves ten times meanwhile.
WRITERS, WRITTEN_EACH, MOVED_ABOUT = 8, 4, 10


def chapters_added_under_one_that_moves(number):
    """Every chapter is added, and the one above is where its last move put it. An add and a move of its parent wait for each
    other, one after the other: the server ends no transaction. Returns the slowest answer, in seconds."""
    scenario = "chapters added under one that moves"
    people = [login("editor@example.test") for _ in range(WRITERS + 1)]
    name = f"{RUN} busy {number}"
    shelves = [chapter(people[0], f"{name} {which}") for which in ("left", "right")]
    parent = chapter(people[0], f"{name} parent", shelves[0])
    before = deadlocks()
    answers = []

    def one_person(which):
        for take in range(MOVED_ABOUT if which == WRITERS else WRITTEN_EACH):
            started = time.monotonic()
            if which == WRITERS:
                answer = call(people[which], "PUT", f"/admin/{CHAPTERS}/{parent}/edit",
                              fields(f"{name} parent", "publish", parent=str(shelves[(take + 1) % 2])))
            else:
                answer = call(people[which], "POST", f"/admin/{CHAPTERS}",
                              fields(f"{name} leaf {which} {take}", "publish", parent=str(parent)))
            answers.append((answer, time.monotonic() - started))

    at_once(WRITERS + 1, one_person)
    expect(scenario, "the answers that were an error", [answer for answer, _ in answers if answer[0] != 302], [])
    leaves = [its for _, _, its, _, title in handbook().values() if title.startswith(f"{name} leaf ")]
    expect(scenario, "the chapters that were added, each under the one that moves", leaves, [parent] * WRITERS * WRITTEN_EACH)
    expect(scenario, "where that one is", row(parent)[2], shelves[MOVED_ABOUT % 2])
    expect(scenario, "transactions the server ended to break a deadlock", deadlocks() - before, 0)
    expect_chapters_in_their_places(scenario, name)
    return max(took for _, took in answers)


def types_at_one_address_at_once(number):
    """A chapter and a question of one title, published at the same moment. Both are at /docs/{slug}, and nothing in the database
    holds two types apart. Where both got the name, the first of the two in the site's order has the address, each time it is asked
    for. Sent one after the other, the second has a name of its own. Returns how often both got it."""
    scenario = "types at one address at once"
    eves = login("editor@example.test")
    met = 0
    public = lambda title, kind: one(f"select public_slug from {TABLE} where title = '{title}' and type = '{kind}'")
    for take in range(MOVES_AT_ONCE):
        title = f"{RUN} shared {number} {take}"
        answers = at_once(2, lambda which: call(eves, "POST", f"/admin/{(CHAPTERS, QUESTIONS)[which]}",
                                                fields(title, "publish", body=f"<p>{(CHAPTERS, QUESTIONS)[which]}</p>")))
        expect(scenario, "the answers", [status for status, _ in answers], [302, 302])
        slugs = [public(title, kind) for kind in (CHAPTERS, QUESTIONS)]
        met += slugs[0] == slugs[1]
        for kind, slug in zip((CHAPTERS, QUESTIONS), slugs):
            page = urllib.request.urlopen(f"{BASE}/docs/{slug}").read().decode()
            expect(scenario, f"what is at /docs/{slug}", f"<p>{CHAPTERS if slug == slugs[0] else kind}</p>" in page, True)
    title = f"{RUN} shared {number} in turn"
    for kind in (CHAPTERS, QUESTIONS):
        call(eves, "POST", f"/admin/{kind}", fields(title, "publish"))
    expect(scenario, "the names of two that came in turn", [public(title, kind) for kind in (CHAPTERS, QUESTIONS)],
           [slug_of(title), f"{slug_of(title)}-2"])
    return met


def an_old_address_changes_hands(number):
    """A chapter that had an address is deleted for good in the same moment in which the one that has it now is renamed. The address
    leads to that one from then on. Then a third is given the name, and has the address.

    A deletion finds the old addresses by their entry, and a save finds one by the address. In MySQL and MariaDB those are two
    indexes, and each of the two can hold what the other asks for next. The server then ends one, and that one is run again: both
    are answered here, and everything is where it belongs. Returns how many the server ended, which in PostgreSQL is none."""
    scenario = "an old address that changes hands"
    eves = login("editor@example.test")
    before = deadlocks()
    for take in range(MOVES_AT_ONCE):
        name = f"{RUN} hands {number} {take}"
        address = slug_of(f"{name} address")
        first, second = chapter(eves, f"{name} first", slug=address), chapter(eves, f"{name} second")
        rename = lambda entry, which, slug: call(eves, "PUT", f"/admin/{CHAPTERS}/{entry}/edit",
                                                 fields(f"{name} {which}", "publish", slug=slug, parent=""))
        act = lambda action: call(eves, "POST", f"/admin/{CHAPTERS}/bulk", {"action": action, "ids[]": [str(first)]})
        rename(first, "first", f"{address}-1")
        expect(scenario, "where the address leads", followed(address), (200, f"{address}-1"))
        rename(second, "second", address)
        expect(scenario, "who has the address now", followed(address), (200, address))
        act("trash")
        answers = at_once(2, lambda which: rename(second, "second", f"{address}-2") if which else act("delete"))
        expect(scenario, "the answers", [status for status, _ in answers], [302, 302])
        expect(scenario, "where the address leads, then", followed(address), (200, f"{address}-2"))
        expect(scenario, "the address of the one that is gone", seen(f"{address}-1"), (404, ""))
        third = chapter(eves, f"{name} third", slug=address)
        expect(scenario, "the address of the third", (followed(address), path_of(third)), ((200, address), address))
    ended = deadlocks() - before
    if POSTGRES:
        expect(scenario, "transactions the server ended to break a deadlock", ended, 0)
    return ended


def a_box_of_what_a_program_writes(number):
    """An editor writes what search engines show of an entry that a program writes, while the program deletes it: nothing is kept of
    an entry that isn't there. Saved by two at once, both are answered, and the words of one of them are there. The entry itself is
    as the program wrote it."""
    scenario = "a box of what a program writes"
    eves = login("editor@example.test")
    title = f"{RUN} program {number}"
    entry, gone = (planted(f"{title} {which}", 1, 0, FUNCTIONS)[0] for which in ("stays", "goes"))
    stands = f"select concat(title, '|', body, '|', updated_at) from {TABLE} where id = {entry}"
    was = one(stands)
    save = lambda which, words: call(eves, "PUT", f"/admin/{FUNCTIONS}/{which}/edit",
                                     {"values[box-seo]": json.dumps({"title": words, "description": ""})})
    kept = lambda which: sql(f"select title from seo_listings where post_id = {which}")
    answers = at_once(2, lambda which: save(entry, f"{RUN} words {which}"))
    expect(scenario, "the answers to two at once", [status for status, _ in answers], [302, 302])
    expect(scenario, "whose words are there", kept(entry) in ([f"{RUN} words 0"], [f"{RUN} words 1"]), True)
    answer, waited = answered_after(Holder().take(gone), lambda: save(gone, f"{RUN} late"),
                                    f"delete from {TABLE} where id = {gone}")
    expect(scenario, "the save waited for the entry", waited, True)
    expect(scenario, "its answer, and what is kept", (answer[0], kept(gone)), (404, []))
    expect(scenario, "the entry itself", one(stands), was)
    sql(f"delete from seo_listings where title like '{RUN} %'")


MENUS = "/admin/nav-menus"
# Six people at three menus, each of them with ten things to do.
MENU_PEOPLE, MENU_STEPS = 6, 10


def save_menu(session, menu):
    """Sends a menu as the script of its screen does, and returns the status of the answer and what it says."""
    request = urllib.request.Request(BASE + MENUS, data=json.dumps(menu).encode(), method="POST")
    for name, value in (("Content-Type", "application/json"), ("Accept", "application/json"),
                        ("Sec-Fetch-Site", "same-origin"), ("Origin", BASE)):
        request.add_header(name, value)
    try:
        answer = session.open(request)
        return answer.status, json.loads(answer.read())
    except urllib.error.HTTPError as error:
        return error.code, json.loads(error.read())


def menu_saved(answer):
    """The key of the menu that a save made or changed."""
    status, said = answer
    assert status == 200, answer
    return int(said["to"].split("menu=")[1])


def some_items(chance, leads, most):
    """Up to `most` items of a menu, none of them more than one level below the one before it."""
    items, level = [], -1
    for _ in range(chance.randrange(most + 1)):
        level = chance.randint(0, min(level + 1, 4))
        items.append({**chance.choice(leads), "level": level})
    return items


def expect_whole_menus(scenario):
    """Whether what the tables have of the menus is menus: no item stands more than one level below the one before it, and
    whatever one leads to is there."""
    before = {}
    for line in sql("select concat(menu_id, '|', level) from content_menu_items order by menu_id, position"):
        menu, level = (int(number) for number in line.split("|"))
        expect(scenario, f"the level of an item of menu {menu} (the one before it has {before.get(menu, -1)})",
               0 <= level <= before.get(menu, -1) + 1, True)
        before[menu] = level
    for leads_to, table in (("entry", TABLE), ("term", "tags")):
        expect(scenario, f"items that lead to what isn't in {table}",
               one(f"select count(*) from content_menu_items where leads_to = '{leads_to}' "
                   f"and target_id not in (select id from {table})"), "0")


def menus_saved_chosen_and_deleted_at_once(number):
    """Six people at three menus that lead to the same pages and categories, for a while. They save them, longer and shorter, and
    take places with them; they choose the menu of each place; they delete for good what is in the menus; and they add menus whose
    names they take from each other, and delete those. Every answer is the screen's own, no save is lost, the server ends no
    transaction to break a deadlock, and every menu is whole at the end. Returns how many saves were made."""
    scenario = "menus saved, chosen and deleted at once"
    adas = login("admin@example.test")
    pages = planted(f"{RUN} menu page {number}", 24, PEOPLE["editor@example.test"], "page")
    groups = [category(adas, f"{RUN} menu group {number} {which}") for which in range(4)]
    leads = ([{"leads_to": "entry", "id": page} for page in pages]
             + [{"leads_to": "term", "id": group} for group in groups]
             + [{"leads_to": "link", "address": "/", "words": "Home"}, {"leads_to": "link", "words": "More"}])
    chance = random.Random(number)
    names = [f"{RUN} menu {number} {which}" for which in ("one", "two", "three")]
    menus = [menu_saved(save_menu(adas, {"name": name, "items": some_items(chance, leads, 60) or leads})) for name in names]
    # Half of the pages go, and two of the categories. They are in the menus by now, and in the Trash they stay there.
    going = pages[::2]
    sql(f"update {TABLE} set status = 'trash', trashed_status = 'draft' where id in ({', '.join(map(str, going))})")
    saves, wrong_answers = [], []
    before = deadlocks()

    def one_person(which):
        chance = random.Random(number * 100 + which)
        versions = dict.fromkeys(menus, 1)
        shown = {"top": None, "foot": None}

        def saves_it(menu):
            ticks = {place: {"shown": shown[place], "ticked": chance.random() < 0.4}
                     for place in shown if chance.random() < 0.5}
            status, said = save_menu(adas, {"id": menu, "version": versions[menu], "name": names[menus.index(menu)],
                                            "items": some_items(chance, leads, 60), "places": ticks})
            if status == 200:
                saves.append(menu)
                versions[menu] += 1
            elif status == 409:
                # As whoever is told does it: theirs is there, and the next time it is this one's in its place.
                versions[menu] = said.get("version", versions[menu])
                shown.update(said.get("places", {}))
            else:
                wrong_answers.append((status, said))

        def chooses():
            places = {place: str(chance.choice([0, *menus])) for place in shown}
            form = {f"place[{place}]": menu for place, menu in places.items()}
            form.update({f"was[{place}]": str(shown[place] or 0) for place in shown})
            return call(adas, "POST", f"{MENUS}/locations", form)[0]

        def adds_and_deletes():
            status, said = save_menu(adas, {"name": f"{RUN} menu {number} more {chance.randrange(2)}",
                                            "items": some_items(chance, leads, 20)})
            if status == 422 and list(said["errors"]) == ["name"]:
                return 302
            return call(adas, "POST", f"{MENUS}/{menu_saved((status, said))}/delete", {})[0]

        for _ in range(MENU_STEPS):
            act = chance.random()
            if act < 0.5:
                saves_it(chance.choice(menus))
                continue
            if act < 0.65:
                status = chooses()
            elif act < 0.8:
                status = call(adas, "POST", "/admin/pages/bulk",
                              {"action": "delete", "ids[]": [str(page) for page in chance.sample(going, 3)]})[0]
            elif act < 0.85:
                status = call(adas, "POST", f"{CATEGORIES}/bulk",
                              {"action": "delete", "ids[]": [str(group) for group in chance.sample(groups[:2], 1)]})[0]
            else:
                status = adds_and_deletes()
            if status != 302:
                wrong_answers.append(status)

    at_once(MENU_PEOPLE, one_person)
    expect(scenario, "answers that are none of the screen's", wrong_answers, [])
    expect(scenario, "transactions the server ended to break a deadlock", deadlocks() - before, 0)
    for menu in menus:
        expect(scenario, "how often a menu was saved, by its own count",
               int(one(f"select version from content_menus where id = {menu}")), 1 + saves.count(menu))
    expect_whole_menus(scenario)
    sql(f"delete from content_menus where name like '{RUN} %'")
    return len(saves)


SCENARIOS = [
    deletions_of_other_entries_at_once,
    bulk_actions_over_the_same_entries_at_once,
    a_page_deleted_while_its_child_pages_are_changed,
    nobody_holds_a_row_by_ticking_it,
    published_while_a_save_waits,
    a_body_cleaned_while_a_save_waits,
    changed_while_a_form_was_open,
    standing_lost_while_a_save_waits,
    a_session_that_ends_while_a_change_waits,
    an_autosave_beside_a_change_of_its_entry,
    standing_lost_while_an_autosave_waits,
    a_writer_deleted_while_their_autosave_waits,
    an_autosave_passes_nobody_who_waits,
    what_somebody_types_keeps_nobody_waiting,
    saves_of_one_entry_at_once_leave_every_version,
    two_windows_and_a_save_at_once,
    many_adds_of_one_title,
    pages_moved_under_each_other,
    a_move_waits_for_the_line_above_its_parent_and_an_add_for_nothing,
    a_parent_that_is_refused_holds_nothing,
    a_line_that_changes_while_it_is_waited_for_is_not_taken,
    refused_parents_beside_an_editors_changes,
    pages_added_under_one_deep_page_at_once,
    allowed_adds_beside_an_editors_moves,
    moves_beside_an_editors_bulk_actions,
    a_change_the_database_ends_is_tried_again,
    a_change_that_waits_too_long_is_given_up_at_the_server_too,
    one_new_tag_typed_on_many_posts_at_once,
    a_name_past_the_numbers_typed_at_once,
    a_tag_added_eight_times_at_once,
    categories_moved_under_each_other,
    categories_added_with_one_name_at_once,
    a_category_added_from_a_posts_form_eight_times_at_once,
    a_category_deleted_while_posts_are_put_under_it,
    a_category_of_many_posts_deleted_while_others_save,
    a_post_filed_while_the_default_waits_for_it_keeps_its_own,
    a_filing_whose_default_goes_meanwhile_takes_another,
    a_default_that_goes_as_it_is_taken_for_one,
    a_post_is_saved_while_a_category_is_deleted_slowly,
    a_tag_deleted_while_a_post_is_added_with_it,
    changes_of_the_tree_beside_each_other,
    the_right_to_categories_lost_while_a_change_waits,
    a_category_deleted_while_a_save_waits_for_it,
    a_term_or_a_post_filed_anew_while_its_save_waits,
    a_post_is_filed_beside_what_it_does_not_name,
    chapters_of_one_name_at_once,
    chapters_moved_under_each_other,
    a_chapter_moved_to_where_its_name_is_taken,
    people_at_every_level_of_one_branch,
    a_chapter_published_while_the_one_above_it_changes,
    a_chapter_deleted_while_others_go_under_it,
    a_chapter_and_the_one_above_it_deleted_at_once,
    a_chapter_deleted_while_a_program_changes_what_is_above_it,
    a_name_taken_as_it_is_handed_up,
    chapters_added_under_one_that_moves,
    types_at_one_address_at_once,
    an_old_address_changes_hands,
    a_box_of_what_a_program_writes,
    menus_saved_chosen_and_deleted_at_once,
    a_client_that_hangs_up,
    a_client_that_hangs_up_inside_the_commit,
]
if ONLY is not None:
    unknown = ONLY - {scenario.__name__ for scenario in [*SCENARIOS, a_copy_told_to_stop_ends_what_is_on_its_way]}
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
one_address = sum(told["types_at_one_address_at_once"])
address_rounds = len(told["types_at_one_address_at_once"])
ended_for_address = sum(told["an_old_address_changes_hands"])
hand_rounds = len(told["an_old_address_changes_hands"])
slowest_chapter = max(told["chapters_added_under_one_that_moves"], default=0.0)
menus_saved = sum(told["menus_saved_chosen_and_deleted_at_once"])

if SITE is not None and (ONLY is None or a_copy_told_to_stop_ends_what_is_on_its_way.__name__ in ONLY):
    a_copy_told_to_stop_ends_what_is_on_its_way()
    ran += 1

# The rows this run made are taken away again: nothing else is touched but the default category, which goes
# with the one a round took away.
sql(f"delete from taggables where taggable_type = 'content_entry' and taggable_id in "
    f"(select id from {TABLE} where title like '{RUN} %')")
sql(f"delete from {TABLE} where title like '{RUN} %'")
sql(f"delete from tags where id in (select tag_id from content_terms where slug like '{RUN}-%')")

# Requests that come one after the other show nothing of two at once, however right each answer is.
if sum(TOGETHER) * 2 < len(TOGETHER):
    wrong.append(f"only {sum(TOGETHER)} of {len(TOGETHER)} groups of requests were on their way at the same moment")

bulk_rounds = len(told["bulk_actions_over_the_same_entries_at_once"])
print(f"{ROUNDS} rounds of {ran // ROUNDS if ROUNDS else 0} scenarios; {bulk_rounds * PILE_PEOPLE * PILE_ACTIONS} bulk actions sent eight at a time over the same "
      f"entries, the slowest answered in {slowest_bulk:.2f}s; {move_rounds * MOVES_AT_ONCE * 2} sets of pages "
      f"moved under each other at once, {moved_at_once} of the moves made and no page left above itself; {cut_and_made} of {len(told['a_client_that_hangs_up']) * 12} cut changes were made, and "
      f"{cut_in_commit} of those cut inside a commit; {kin_rounds} pages with {KIN} child pages deleted while "
      f"their children were changed, the server ending {ended_for_kin} transactions that were then run again; "
      f"{one_address} of {address_rounds * MOVES_AT_ONCE} chapters and questions of one title got one address in the same "
      f"instant; {hand_rounds * MOVES_AT_ONCE} old addresses changed hands while the one that had them first was deleted, the "
      f"server ending {ended_for_address} transactions that were then run again; "
      f"the slowest of the chapters added under one that moves was there in {slowest_chapter:.2f}s; "
      f"menus were saved {menus_saved} times while others chose, deleted and saved them; "
      f"{ended_in_all} transactions ended by the server in the whole run; "
      f"{sum(TOGETHER)} of {len(TOGETHER)} groups of requests were all on their way before the first was answered"
      + ("" if LOG else "; no log named, so no line was looked for"))
if wrong:
    print(f"{len(wrong)} wrong:")
    for line in wrong:
        print("  " + line)
    sys.exit(1)
print("Every round ended right.")
