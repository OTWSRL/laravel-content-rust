#!/bin/sh
# Everything CI runs, in one command: ./test-all.sh
# It stops at the first failure and exits with that step's status.
#
# ./test-all.sh --quick runs the part that needs no database server, in a few minutes: format,
# lint, where an item of a menu can go, the Rust tests on SQLite and the crate as it is packed. It is
# the check before a push; the whole script is the check before a release.
#
# ./test-all.sh --part <part> runs one of the parts the whole is in, for where a run may take only so
# long: rust, races and browsers. The first two run each by itself, on its own copy of the servers,
# because both empty the same two databases; the browser tests need no server. It is the whole only
# when every one has passed on one commit, which is what the last line of each names. The first two are in smaller parts
# again, each run by its own name: rust-postgres (with what needs no server), rust-mysql (with MariaDB) and rust-mysql80
# (the oldest MySQL), and the requests on one server (races-postgres). `parts_of` below says which step is in which, and
# `servers_of` which servers a part asks for. On GitHub each of the smallest is a job of its own.
#
# The Rust tests run on SQLite, PostgreSQL, MySQL and MariaDB, on the oldest MySQL and MariaDB the framework
# runs on (8.0.19 and 10.6) too, the check of requests sent at once on the three servers, and the browser tests
# in Chromium, Firefox and WebKit. What a migration
# and a change ask of their server is run on PostgreSQL 11 too, which knows less of it. The servers
# come from tests/databases.yml and have to be running: this script says how to start them, and
# never starts, stops or removes them itself. The package and the example site are checked with the oldest Rust that
# Cargo.toml promises too (tests/oldest-rust.sh), which has to be installed: without it the script stops and says how.
#
# They are the Compose project `content-tests`, listening on 54771 (PostgreSQL), 54772
# (PostgreSQL 11), 33771 (MySQL), 33772 (MariaDB), 33773 (MariaDB 10.6) and 33774 (MySQL 8.0.19), on this machine's own
# address. No variable names another project or another port: this script makes and drops databases, and they are on these
# servers and no others.
#
# The databases it makes and drops are `content_tests`, `content_e2e` and the copies of the first
# that the framework makes for tests running at once, `content_tests_<number>` and
# `content_tests_unit_<number>`. It touches no other. Two runs at once would share those names: run one at a time.
set -eu
# A shell that sets this would send `cd` to another folder of the same name.
unset CDPATH
# The start script is told its database by this script, each time it is run. What a shell
# exported for it earlier plays no part.
unset E2E_DATABASE E2E_DATABASE_URL
# Nothing here runs Compose, and what a shell set for it reaches nothing this script starts.
for name in $(env | sed -n 's/^\(COMPOSE_[A-Za-z0-9_]*\)=.*/\1/p'); do
    unset "$name"
done
cd "$(dirname "$0")"
# Every script is read to its end before anything runs. On a Mac, sh ends with 0 when a mistake in the writing stops a
# script that has set a trap, and that would look like a run that passed.
for script in test-all.sh tests/*.sh; do sh -n "$script"; done
# Each of them is run with --part, and together they are the whole. What stands before the hyphen is a part as well:
# all of those that begin with it.
PARTS='rust-postgres rust-mysql rust-mysql80 races-postgres races-mysql races-mariadb browsers'
usage() {
    echo "usage: ./test-all.sh [--quick | --part $(printf '%s' "$PARTS" | tr ' ' '|')]" >&2
    exit 2
}
quick=
part=
case "${1:-}" in
    '') ;;
    --quick) quick=1 ;;
    --part)
        [ "$#" -eq 2 ] || usage
        for known in $PARTS; do
            case "$known" in "$2" | "$2"-*) part=$2 ;; esac
        done
        [ -n "$part" ] || usage
        ;;
    *) usage ;;
esac
# The application this script starts, once it has started one. Nothing a shell exported under
# this name is ever stopped by the script.
site=

# The parts a step is run in, by its name. A step that isn't here would be missed by every part, so
# it stops the script, whichever way it is run: tests/parts.sh.
parts_of() {
    case "$1" in
        "The start script takes a server's name and no address, and runs the binary cargo built") echo "$PARTS" ;;
        "Databases: PostgreSQL, MySQL and MariaDB") echo "${PARTS% browsers}" ;;
        "Rust: format, lint" | \
            "Where an item of a menu can go" | \
            "The oldest Rust that Cargo.toml promises" | \
            "Rust tests on SQLite" | \
            "Rust tests on postgres" | \
            "What a migration and a change ask of their server, on PostgreSQL 11" | \
            "The crate as it is packed") echo rust-postgres ;;
        "Rust tests on MySQL 8.0.19") echo rust-mysql80 ;;
        "Rust tests on "*) echo rust-mysql ;;
        "Requests at once on postgres") echo races-postgres ;;
        "Requests at once on mysql") echo races-mysql ;;
        "Requests at once on "*) echo races-mariadb ;;
        "Browser tests in Chromium, Firefox and WebKit") echo browsers ;;
    esac
}
# The servers of tests/databases.yml that a part asks for. The whole asks for all of them.
servers_of() {
    case "$1" in
        rust-postgres) echo "postgres postgres11" ;;
        rust-mysql) echo "mysql mariadb mariadb106" ;;
        rust-mysql80) echo mysql80 ;;
        races) echo "postgres mysql mariadb" ;;
        races-*) echo "${1#races-}" ;;
        # The browser tests run on SQLite.
        browsers) ;;
        *) echo "postgres postgres11 mysql mysql80 mariadb mariadb106" ;;
    esac
}
in_a_part() {
    if [ -z "$(parts_of "$1")" ]; then
        echo "The step \"$1\" is in no part, so ./test-all.sh --part would never run it. Say in parts_of, in test-all.sh, which part runs it." >&2
        exit 1
    fi
}
# Begins a step. What it runs stands behind `here`, which says whether the step is run this time.
step() {
    in_a_part "$1"
    now=
    for its in $(parts_of "$1"); do
        case "$its" in "${part:-$its}" | "$part"-*) now=1 ;; esac
    done
    if [ -n "$now" ]; then printf '\n== %s\n' "$1"; fi
}
here() { [ -n "$now" ]; }

# Asked of every step before the first, and not of the last one after most of an hour.
sed -n 's/^ *step "\(.*\)"$/\1/p' test-all.sh | while IFS= read -r name; do in_a_part "$name"; done

# What is tested, for a part's word: the commit it began on.
commit=$(git rev-parse --short HEAD 2>/dev/null || echo unknown)
if [ -n "$(git status --porcelain 2>/dev/null)" ]; then commit="$commit and what isn't committed"; fi

# Refuses <lock file> unless it holds the framework in exactly one version. The package, the
# admin it builds against and Spatie's crates each name the framework themselves, and Spatie's
# take the minor before and the next one too: Cargo then keeps both, the build has two frameworks
# whose types are not each other's, and what was tested is not what an application gets.
# `./tests/framework.sh` runs this on lock files of its own.
one_framework() {
    versions=$(sed -n '/^name = "laravel-rust"$/{n;s/^version = "\(.*\)"$/\1/p;}' "$1" | sort -u | tr '\n' ' ')
    set -- "$1" $versions
    if [ $# -ne 2 ]; then
        lock=$1
        shift
        echo "$lock holds laravel-rust in $# versions ($*), and has to hold exactly one." >&2
        for version in "$@"; do
            case "$version" in
                0.7.*) ;;
                *) echo "The package is on 0.7: cargo update -p laravel-rust@$version --precise 0.7.0" >&2 ;;
            esac
        done
        return 1
    fi
}

postgres() { docker exec content-tests-postgres-1 psql -U postgres "$@"; }
postgres11() { docker exec content-tests-postgres11-1 psql -U postgres "$@"; }
mysql() { docker exec content-tests-mysql-1 mysql -uroot "$@"; }
mysql80() { docker exec content-tests-mysql80-1 mysql -uroot "$@"; }
mariadb() { docker exec content-tests-mariadb-1 mariadb -uroot "$@"; }
mariadb106() { docker exec content-tests-mariadb106-1 mariadb -uroot "$@"; }
# name | where the server listens | a command that runs SQL in content_e2e
SERVERS='postgres|postgres://postgres@127.0.0.1:54771|docker exec content-tests-postgres-1 psql -U postgres -At -d content_e2e -c
mysql|mysql://root@127.0.0.1:33771|docker exec content-tests-mysql-1 mysql -uroot -N -B content_e2e -e
mariadb|mariadb://root@127.0.0.1:33772|docker exec content-tests-mariadb-1 mariadb -uroot -N -B content_e2e -e'
PORT=8771

step "The start script takes a server's name and no address, and runs the binary cargo built"
# It empties the database it runs on. Each of these must be refused before anything is built or run.
for asked in 'postgres://postgres@127.0.0.1:54771/content_e2e' 'mysql${E2E_PASSWORD}' 'sqlite ' 'POSTGRES' '/content_e2e' "$(printf 'mysql\nDB_DATABASE=x')"; do
    if said=$(E2E_DATABASE="$asked" E2E_PASSWORD='/precious?x=' ./e2e/serve.sh 2>&1); then
        echo "e2e/serve.sh ran with E2E_DATABASE=$asked" >&2
        exit 1
    fi
    case "$said" in
        "E2E_DATABASE is one of sqlite, postgres, mysql or mariadb"*) ;;
        *)
            echo "e2e/serve.sh was not stopped by its own rule for E2E_DATABASE=$asked: $said" >&2
            exit 1
            ;;
    esac
done
# An address is refused out loud, not passed over: whoever sets one expects it to be used.
if said=$(E2E_DATABASE_URL='postgres://postgres@127.0.0.1:54771/content_e2e' E2E_PASSWORD=x ./e2e/serve.sh 2>&1); then
    echo "e2e/serve.sh ran with E2E_DATABASE_URL set" >&2
    exit 1
fi
case "$said" in
    "E2E_DATABASE_URL is not read"*) ;;
    *)
        echo "e2e/serve.sh did not refuse E2E_DATABASE_URL: $said" >&2
        exit 1
        ;;
esac
./tests/built.sh
./tests/listener.sh
./tests/framework.sh
./tests/parts.sh
one_framework Cargo.lock

step "Rust: format, lint"
if here; then
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings
fi

# The screen's script, without a browser: no other test goes through every menu there can be.
step "Where an item of a menu can go"
if here; then node --test tests/menus.mjs; fi

# The crate as it would be published.
packed_crate() {
    step "The crate as it is packed"
    here || return 0
    # `--offline`: the list needs nothing from a registry, and asking one would tell it this crate's
    # name and its admin's before either is published.
    packed=$(cargo package --list --allow-dirty --offline)
    # Only what git keeps is published. Cargo writes the first three itself.
    while IFS= read -r file; do
        case "$file" in .cargo_vcs_info.json | Cargo.toml.orig | Cargo.lock) continue ;; esac
        if ! git ls-files --error-unmatch -- "$file" >/dev/null 2>&1; then
            echo "The crate would publish $file, which git doesn't keep." >&2
            exit 1
        fi
    done <<LIST
$packed
LIST
    # Everything the build reads goes out: the sources, what `make:theme` writes a theme from, the admin's screens, and the
    # migrations the crate carries.
    git ls-files -- src stubs resources database/migrations build.rs | while IFS= read -r file; do
        if ! printf '%s\n' "$packed" | grep -qxF -- "$file"; then
            echo "The crate would be published without $file." >&2
            exit 1
        fi
    done
    # Cargo packs and builds the crate alone only once the admin it names is on a registry. Until
    # then the two checks above stand for it.
}

if [ -n "$quick" ]; then
    step "Rust tests on SQLite"
    cargo test --workspace --locked
    packed_crate
    printf '\nQuick: the three database servers and the browser tests were not run.\n'
    exit 0
fi

step "The oldest Rust that Cargo.toml promises"
# Before the long part: a machine that doesn't have it is told so at once.
if here; then ./tests/oldest-rust.sh; fi

# A part that asks for no server runs through the lines down to the site's port with nothing to do.
step "Databases: PostgreSQL, MySQL and MariaDB"
if here && ! docker info >/dev/null 2>&1; then
    echo "Docker isn't running, and the tests need it for PostgreSQL, MySQL and MariaDB. Start Docker and run this again." >&2
    exit 1
fi
# The servers are not this script's to start, stop or remove. Five versions of it and of
# the admin's tried to tell their own containers from someone else's, and each got it wrong once,
# with someone's databases gone. So it asks for those it uses, running and healthy, and touches
# nothing of theirs but its own two databases and the copies the tests make of one of them.
servers=$(servers_of "$part")
START="docker compose -p content-tests -f tests/databases.yml up -d --wait $servers"
for server in $servers; do
    state=$(docker inspect --format '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{end}}' "content-tests-$server-1" 2>/dev/null || true)
    if [ "$state" != "running healthy" ]; then
        echo "The test database content-tests-$server-1 isn't running and healthy (it is: ${state:-not there})." >&2
        echo "Start them with:  $START" >&2
        echo "and remove them when you are done with:  docker compose -p content-tests -f tests/databases.yml down --volumes" >&2
        exit 1
    fi
done
# Drops a database of this script's own and no other: one of the two it makes, or a copy of the
# tests' database by the exact names the framework gives its copies. Anything else is refused
# here, whatever the list it came from holds.
drop() {
    case "$2" in
        content_tests | content_e2e) ;;
        content_tests_unit_* | content_tests_*)
            number=${2#content_tests_}
            case "${number#unit_}" in *[!0-9]* | "") echo "Not dropping '$2'." >&2; return 0 ;; esac ;;
        *) echo "Not dropping '$2'." >&2; return 0 ;;
    esac
    case "$1" in
        postgres) postgres -qc "DROP DATABASE IF EXISTS \"$2\" WITH (FORCE)" >/dev/null 2>&1 || true ;;
        # It has no words for dropping one that somebody is connected to. Nobody is, once the tests are through.
        postgres11) postgres11 -qc "DROP DATABASE IF EXISTS \"$2\"" >/dev/null 2>&1 || true ;;
        mysql) mysql -e "DROP DATABASE IF EXISTS \`$2\`" >/dev/null 2>&1 || true ;;
        mysql80) mysql80 -e "DROP DATABASE IF EXISTS \`$2\`" >/dev/null 2>&1 || true ;;
        mariadb) mariadb -e "DROP DATABASE IF EXISTS \`$2\`" >/dev/null 2>&1 || true ;;
        mariadb106) mariadb106 -e "DROP DATABASE IF EXISTS \`$2\`" >/dev/null 2>&1 || true ;;
    esac
}
# The copies of the tests' database that the framework makes, one for each test running at once:
# content_tests_<number>, and content_tests_unit_<number> for a crate's unit tests.
drop_copies() {
    for server in $servers; do
        case "$server" in
            postgres | postgres11) copies=$("$server" -Atc "SELECT datname FROM pg_database WHERE datname LIKE 'content\_tests\_%'" 2>/dev/null || true) ;;
            *) copies=$("$server" -N -B -e "SHOW DATABASES LIKE 'content\_tests\_%'" 2>/dev/null || true) ;;
        esac
        for copy in $copies; do drop "$server" "$copy"; done
    done
}
made_databases=
tidy_up() {
    if [ -n "$site" ]; then kill "$site" 2>/dev/null || true; fi
    if [ -n "$made_databases" ]; then
        drop_copies
        for server in $servers; do
            for database in content_tests content_e2e; do drop "$server" "$database"; done
        done
    fi
}
trap tidy_up EXIT
# An interrupt ends the script through the same door, so nothing it started is left running.
trap 'exit 130' INT TERM
# The tests reach the servers by their ports, and this script by their containers' names. Where
# the two don't meet (containers of this name made some other way), the tests would run on
# whatever else listens there: so each container is asked where it listens.
ports_of() {
    case "$1" in
        postgres) echo "5432 54771" ;;
        postgres11) echo "5432 54772" ;;
        mysql) echo "3306 33771" ;;
        mariadb) echo "3306 33772" ;;
        mariadb106) echo "3306 33773" ;;
        mysql80) echo "3306 33774" ;;
    esac
}
for server in $servers; do
    set -- "$server" $(ports_of "$server")
    listens=$(docker port "content-tests-$1-1" "$2" 2>/dev/null || true)
    if [ "$listens" != "127.0.0.1:$3" ]; then
        echo "content-tests-$1-1 listens on '$listens' and not on 127.0.0.1:$3: it wasn't made from tests/databases.yml." >&2
        echo "Remove them with:  docker compose -p content-tests -f tests/databases.yml down --volumes" >&2
        echo "and start them with:  $START" >&2
        exit 1
    fi
done
made_databases=yes
drop_copies
for server in $servers; do
    for database in content_tests content_e2e; do
        drop "$server" "$database"
        case "$server" in
            postgres | postgres11) "$server" -qc "CREATE DATABASE $database" ;;
            *) "$server" -e "CREATE DATABASE $database" ;;
        esac
    done
done
# The site listens on this port. Something else there would be taken for it, and signed in to
# with the test accounts' password.
port_is_free() { ! lsof -nP -iTCP:$PORT -sTCP:LISTEN >/dev/null 2>&1; }
# The processes that listen on the site's port, on any address of this machine: one id to a line.
listeners() { lsof -nP -iTCP:$PORT -sTCP:LISTEN -t 2>/dev/null | sort -u || true; }
# Stops the script unless the one listener on the port is the site it started. `serve.sh` ends
# by becoming the site, so the site's process is the one this script started.
the_site_listens() {
    listening=$(listeners)
    if [ "$listening" != "$site" ]; then
        echo "On port $PORT listens process $(echo $listening), and not the site this script started on $1 ($site). Nothing was asked of it." >&2
        exit 1
    fi
}
if ! port_is_free; then
    echo "Something is already listening on port $PORT, which the test site uses. Stop it and run this again." >&2
    exit 1
fi

# How a server stands, and since when: the same before a step and after it, unless the server ended in between.
stands() { docker inspect --format '{{.State.Status}} since {{.State.StartedAt}}' "content-tests-$1-1" 2>/dev/null || true; }
# Stops the script if <server> doesn't stand as it did, with that as the reason and the server's last words. What was asked
# of it from then on says only that a connection was lost, or refused. After a step that failed it is given a moment: a
# server writes its last words before it is gone.
still_stands() {
    [ "$3" -eq 0 ] || sleep 3
    [ "$(stands "$1")" != "$2" ] || return 0
    echo >&2
    docker logs --tail 60 "content-tests-$1-1" >&2 || true
    echo "The server content-tests-$1-1 ended while this step ran, and that is why the step failed. Above are its last words." >&2
    exit 1
}
# The Rust tests on one server: <server> <its address> <what cargo is told besides>.
tests_on() {
    on=$1
    address=$2
    shift 2
    began=$(stands "$on")
    status=0
    CONTENT_TEST_DATABASE_URL="$address/content_tests" cargo test --locked "$@" || status=$?
    still_stands "$on" "$began" "$status"
    return "$status"
}

step "Rust tests on SQLite"
if here; then
    cargo test --workspace --locked
    # The tests that wait for real minutes, which --quick leaves out.
    cargo test --locked --test search_engines -- --ignored
fi
# The list is read on its own descriptor: the commands in the loop have the terminal to themselves.
while IFS='|' read -r name url _ <&3; do
    step "Rust tests on $name"
    here || continue
    tests_on "$name" "$url" --workspace
done 3<<LIST
$SERVERS
LIST
step "What a migration and a change ask of their server, on PostgreSQL 11"
if here; then
    tests_on postgres11 postgres://postgres@127.0.0.1:54772 \
        --test tables --test upgrade --test before_revisions --test history --test on_a_server --test left_behind \
        --test old_addresses --test nested --test site_kept
fi
step "Rust tests on MariaDB 10.6"
if here; then tests_on mariadb106 mariadb://root@127.0.0.1:33773 --workspace; fi
step "Rust tests on MySQL 8.0.19"
if here; then tests_on mysql80 mysql://root@127.0.0.1:33774 --workspace; fi

packed_crate

# The test accounts' password: made here for this run, kept in this script's memory and the
# site's own, and gone with the database it is in.
password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
while IFS='|' read -r name url sql <&3; do
    step "Requests at once on $name"
    here || continue
    if ! port_is_free; then
        echo "Something is listening on port $PORT, and it isn't this script's site." >&2
        exit 1
    fi
    # The site logs to stderr. The check reads the log for the line a change leaves. It is kept
    # out of e2e/.run, which the site's start empties.
    mkdir -p target
    log="$PWD/target/e2e-serve.log"
    began=$(stands "$name")
    E2E_DATABASE="$name" E2E_PASSWORD="$password" ./e2e/serve.sh >/dev/null 2>"$log" &
    site=$!
    tries=0
    # Nothing is asked of the port until something listens there, and then only if that is the
    # process this script started. The port was free a moment ago, but the site builds, migrates
    # and seeds before it listens: whatever took the port in those seconds would be taken for
    # the site, asked for its pages and sent the test accounts' password.
    until [ -n "$(listeners)" ]; do
        tries=$((tries + 1))
        if [ "$tries" -gt 1200 ] || ! kill -0 "$site" 2>/dev/null; then
            echo "The site didn't start on $name. Its log is $log." >&2
            exit 1
        fi
        sleep 0.5
    done
    the_site_listens "$name"
    until curl -s -o /dev/null "http://127.0.0.1:$PORT/admin/login"; do
        tries=$((tries + 1))
        # Only the site this script started is waited for: once it is gone, whatever answers
        # on the port is something else.
        if [ "$tries" -gt 1200 ] || ! kill -0 "$site" 2>/dev/null; then
            echo "The site didn't start on $name. Its log is $log." >&2
            exit 1
        fi
        sleep 0.5
    done
    if ! kill -0 "$site" 2>/dev/null; then
        echo "The site stopped on $name before it could be checked." >&2
        exit 1
    fi
    the_site_listens "$name"
    status=0
    # serve.sh ends by becoming the site: this is the process the check tells to stop when it has done the rest.
    E2E_PASSWORD="$password" CONTENT_E2E_LOG="$log" CONTENT_E2E_PID="$site" \
        python3 tests/concurrency.py "http://127.0.0.1:$PORT" "$sql" || status=$?
    kill "$site" 2>/dev/null || true
    wait "$site" 2>/dev/null || true
    site=
    still_stands "$name" "$began" "$status"
    [ "$status" -eq 0 ] || exit "$status"
done 3<<LIST
$SERVERS
LIST

step "Browser tests in Chromium, Firefox and WebKit"
if here; then
    npm ci --no-audit --no-fund
    npx tsc --noEmit
    E2E_ENGINES=all npx playwright test
fi

if [ -n "$part" ]; then
    printf '\nPart %s of test-all.sh passed, on commit %s.\n' "$part" "$commit"
else
    printf '\nAll checks passed.\n'
fi
