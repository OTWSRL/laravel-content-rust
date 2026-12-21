#!/bin/sh
# Starts the host application, with a fresh database and one test account for each role.
#
# It empties the database it runs on. So where it runs is not something it can be told: it runs
# on its own SQLite file, or, with E2E_DATABASE set to postgres, mysql or mariadb, on the
# database named content_e2e on this machine's server of that kind, at the address written
# below. No address is taken from the shell: the admin's script took one and checked it, and
# four versions of that check were talked past. The one thing read is the server's port, as
# tests/databases.yml reads it, and it is digits or it is refused.
#
# Nothing else decides where the tables are dropped either. The application reads its settings
# from the shell and from a .env file in the folder it is started in, so it is started in a
# folder of this script's own (e2e/.run), with a .env made of the lines below, and with none of
# the shell's variables. site/.env, which a developer may have pointed anywhere, is never read.
set -eu
# A shell that sets these would send `cd` and the build somewhere else.
unset CDPATH CARGO_BUILD_TARGET
cd "$(dirname "$0")"
here=$(pwd)
run="$here/.run"

# A port as tests/databases.yml takes it: the variable when it is set, or the default.
port() {
    case "$1" in
        *[!0-9]* | "") echo "A database port is digits only." >&2; exit 1 ;;
        *) printf '%s' "$1" ;;
    esac
}

case "${E2E_DATABASE:-sqlite}" in
    sqlite)
        connection=sqlite
        url="sqlite://storage/app/e2e.sqlite?mode=rwc"
        ;;
    postgres)
        connection=postgres
        url="postgres://postgres@127.0.0.1:$(port "${CONTENT_PG_PORT:-54771}")/content_e2e"
        ;;
    mysql)
        connection=mysql
        url="mysql://root@127.0.0.1:$(port "${CONTENT_MYSQL_PORT:-33771}")/content_e2e"
        ;;
    mariadb)
        connection=mariadb
        url="mariadb://root@127.0.0.1:$(port "${CONTENT_MARIADB_PORT:-33772}")/content_e2e"
        ;;
    *)
        echo "E2E_DATABASE is one of sqlite, postgres, mysql or mariadb: the servers of tests/databases.yml." >&2
        echo "This script empties its database, so it takes no address of anyone's choosing." >&2
        exit 1
        ;;
esac

(cd ../site && cargo build --locked -p content-site)
# Where cargo put it: the repository's own target folder, unless the shell names another.
target=$(cd ../site && cargo metadata --format-version 1 --no-deps |
    python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
bin="$target/debug/content-site"

# The application's folder: made new each time, so nothing in it is left from another run.
rm -rf "$run"
mkdir -p "$run/storage/app"
cat > "$run/.env" <<ENV
APP_NAME="Content Site"
APP_ENV=local
APP_KEY=
APP_DEBUG=true
APP_URL=http://127.0.0.1:8771
LOG_CHANNEL=stderr
LOG_LEVEL=info
DB_CONNECTION=$connection
DATABASE_URL=$url
SESSION_DRIVER=database
CACHE_STORE=database
QUEUE_CONNECTION=sync
MAIL_MAILER=log
BCRYPT_ROUNDS=4
ENV
cd "$run"

# The application gets these and nothing else of the shell's.
site() {
    env -i PATH="$PATH" HOME="$HOME" E2E_PASSWORD="${E2E_PASSWORD:-}" "$bin" "$@"
}

site key:generate
site migrate:fresh --force
site e2e:seed

exec env -i PATH="$PATH" HOME="$HOME" "$bin" serve --host 127.0.0.1 --port 8771
