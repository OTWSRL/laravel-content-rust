#!/bin/sh
# Everything CI runs, in one command: ./test-all.sh
# It stops at the first failure and exits with that step's status.
#
# The Rust tests run on SQLite, PostgreSQL, MySQL and MariaDB, and the check of two requests at
# once on the three servers. The servers come from tests/databases.yml, so Docker has to be
# running: this starts them, and stops them again unless they were already up.
#
# Its own servers listen on 54771 (PostgreSQL), 33771 (MySQL) and 33772 (MariaDB), on this
# machine only. Another port for one of them goes in CONTENT_PG_PORT, CONTENT_MYSQL_PORT or
# CONTENT_MARIADB_PORT.
#
# Where three such servers already run for other work, name them and this starts and stops
# none: it then only makes, and afterwards drops, its own databases on them.
#
#   CONTENT_DB_PROJECT=admin-tests CONTENT_PG_PORT=54339 CONTENT_MYSQL_PORT=33069 \
#       CONTENT_MARIADB_PORT=33079 ./test-all.sh
#
# The databases it makes and drops are `content_tests`, `content_e2e` and the copies of the first
# that the framework makes for tests running at once, `content_tests_unit_<number>`. It touches
# no other. Two runs at once on the same servers would share those names: run one at a time.
set -eu
cd "$(dirname "$0")"

step() { printf '\n== %s\n' "$1"; }

PROJECT="${CONTENT_DB_PROJECT:-content-tests}"
PG_PORT="${CONTENT_PG_PORT:-54771}"
MYSQL_PORT="${CONTENT_MYSQL_PORT:-33771}"
MARIADB_PORT="${CONTENT_MARIADB_PORT:-33772}"
# A container's name and a port are put into commands below: they are held to what such a name
# and a port can be.
case "$PROJECT" in
    *[!a-z0-9-]* | "") echo "CONTENT_DB_PROJECT must be a compose project's name: lowercase letters, digits and hyphens." >&2; exit 1 ;;
esac
for port in "$PG_PORT" "$MYSQL_PORT" "$MARIADB_PORT"; do
    case "$port" in
        *[!0-9]* | "") echo "A database port must be a number, and one of them is '$port'." >&2; exit 1 ;;
    esac
done
# The servers are this script's own when it runs them from its own file under its own name.
if [ "$PROJECT" = content-tests ]; then own_servers=yes; else own_servers=; fi
DATABASES="docker compose -f tests/databases.yml"
export CONTENT_PG_PORT="$PG_PORT" CONTENT_MYSQL_PORT="$MYSQL_PORT" CONTENT_MARIADB_PORT="$MARIADB_PORT"

postgres() { docker exec "$PROJECT-postgres-1" psql -U postgres "$@"; }
mysql() { docker exec "$PROJECT-mysql-1" mysql -uroot "$@"; }
mariadb() { docker exec "$PROJECT-mariadb-1" mariadb -uroot "$@"; }
# name | where the server listens | a command that runs SQL in content_e2e
SERVERS="postgres|postgres://postgres@127.0.0.1:$PG_PORT|docker exec $PROJECT-postgres-1 psql -U postgres -At -d content_e2e -c
mysql|mysql://root@127.0.0.1:$MYSQL_PORT|docker exec $PROJECT-mysql-1 mysql -uroot -N -B content_e2e -e
mariadb|mariadb://root@127.0.0.1:$MARIADB_PORT|docker exec $PROJECT-mariadb-1 mariadb -uroot -N -B content_e2e -e"
PORT=8771

step "Rust: format, lint"
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings

step "Databases: PostgreSQL, MySQL and MariaDB"
if ! docker info >/dev/null 2>&1; then
    echo "Docker isn't running, and the tests need it for PostgreSQL, MySQL and MariaDB. Start Docker and run this again." >&2
    exit 1
fi
already_up=
if [ -n "$own_servers" ]; then
    already_up=$($DATABASES ps -q)
else
    for server in postgres mysql mariadb; do
        if [ "$(docker inspect -f '{{.State.Running}}' "$PROJECT-$server-1" 2>/dev/null)" != true ]; then
            echo "CONTENT_DB_PROJECT names '$PROJECT', and its container $PROJECT-$server-1 isn't running. This script starts only its own." >&2
            exit 1
        fi
    done
fi
# Drops a database of this script's own and no other: one of the two it makes, or a copy of the
# tests' database by the exact name the framework gives one. Anything else is refused here,
# whatever the list it came from holds.
drop() {
    case "$2" in
        content_tests | content_e2e) ;;
        content_tests_unit_*)
            case "${2#content_tests_unit_}" in *[!0-9]* | "") echo "Not dropping '$2'." >&2; return 0 ;; esac ;;
        *) echo "Not dropping '$2'." >&2; return 0 ;;
    esac
    case "$1" in
        postgres) postgres -qc "DROP DATABASE IF EXISTS \"$2\" WITH (FORCE)" >/dev/null 2>&1 || true ;;
        mysql) mysql -e "DROP DATABASE IF EXISTS \`$2\`" >/dev/null 2>&1 || true ;;
        mariadb) mariadb -e "DROP DATABASE IF EXISTS \`$2\`" >/dev/null 2>&1 || true ;;
    esac
}
# The copies of the tests' database that the framework makes, one for each test running at once.
drop_copies() {
    for copy in $(postgres -Atc "SELECT datname FROM pg_database WHERE datname LIKE 'content\_tests\_unit\_%'" 2>/dev/null); do
        drop postgres "$copy"
    done
    for server in mysql mariadb; do
        for copy in $("$server" -N -B -e "SHOW DATABASES LIKE 'content\_tests\_unit\_%'" 2>/dev/null); do
            drop "$server" "$copy"
        done
    done
}
made_databases=
clean_up() {
    if [ -n "${site:-}" ]; then kill "$site" 2>/dev/null || true; fi
    if [ -n "$own_servers" ] && [ -z "$already_up" ]; then
        $DATABASES down --volumes >/dev/null 2>&1 || true
    elif [ -n "$made_databases" ]; then
        drop_copies
        for server in postgres mysql mariadb; do
            for database in content_tests content_e2e; do drop "$server" "$database"; done
        done
    fi
}
trap clean_up EXIT
# An interrupt ends the script through the same door, so nothing it started is left running.
trap 'exit 130' INT TERM
if [ -n "$own_servers" ]; then
    $DATABASES up -d --wait
fi
made_databases=yes
drop_copies
for database in content_tests content_e2e; do
    drop postgres "$database"
    drop mysql "$database"
    drop mariadb "$database"
    postgres -qc "CREATE DATABASE $database"
    mysql -e "CREATE DATABASE $database"
    mariadb -e "CREATE DATABASE $database"
done
# The site listens on this port. Something else there would be taken for it, and signed in to
# with the test accounts' password.
port_is_free() { ! lsof -nP -iTCP:$PORT -sTCP:LISTEN >/dev/null 2>&1; }
if ! port_is_free; then
    echo "Something is already listening on port $PORT, which the test site uses. Stop it and run this again." >&2
    exit 1
fi

step "Rust tests on SQLite"
cargo test --workspace --locked
# The list is read on its own descriptor: the commands in the loop have the terminal to themselves.
while IFS='|' read -r name url _ <&3; do
    step "Rust tests on $name"
    CONTENT_TEST_DATABASE_URL="$url/content_tests" cargo test --workspace --locked
done 3<<LIST
$SERVERS
LIST

# The test accounts' password: made here for this run, kept in this script's memory and the
# site's own, and gone with the database it is in.
password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
while IFS='|' read -r name url sql <&3; do
    step "Two requests at once on $name"
    if ! port_is_free; then
        echo "Something is listening on port $PORT, and it isn't this script's site." >&2
        exit 1
    fi
    # The site logs to stderr. The check reads the log for the line a change leaves. It is kept
    # out of e2e/.run, which the site's start empties.
    mkdir -p target
    log="$PWD/target/e2e-serve.log"
    E2E_DATABASE="$name" CONTENT_PG_PORT="$PG_PORT" CONTENT_MYSQL_PORT="$MYSQL_PORT" CONTENT_MARIADB_PORT="$MARIADB_PORT" \
        E2E_PASSWORD="$password" ./e2e/serve.sh >/dev/null 2>"$log" &
    site=$!
    tries=0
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
    status=0
    E2E_PASSWORD="$password" CONTENT_E2E_LOG="$log" python3 tests/concurrency.py "http://127.0.0.1:$PORT" "$sql" || status=$?
    # serve.sh ends by becoming the site, so this stops the site.
    kill "$site" 2>/dev/null || true
    wait "$site" 2>/dev/null || true
    site=
    [ "$status" -eq 0 ] || exit "$status"
done 3<<LIST
$SERVERS
LIST

printf '\nAll checks passed.\n'
