#!/bin/sh
# Starts the host application, with a fresh database and one test account for each role.
#
# It empties the database it runs on. So where it runs is not something it can be told: it runs
# on its own SQLite file, or, with E2E_DATABASE set to postgres, mysql or mariadb, on the
# database named content_e2e on that server of tests/databases.yml, at the address written
# below. No address and no port is taken from the shell: the admin's script took an address and
# checked it, and four versions of that check were talked past.
#
# Nothing else decides where the tables are dropped either. The application reads its settings
# from the shell and from a .env file in the folder it is started in, so it is started in a
# folder of this script's own (e2e/.run), with a .env made of the lines below, and with none of
# the shell's variables. site/.env, which a developer may have pointed anywhere, is never read.
set -eu
# A shell that sets this would send `cd` to another folder of the same name.
unset CDPATH
cd "$(dirname "$0")"
here=$(pwd)
run="$here/.run"

# The admin's start script once read an address from this variable. Whoever sets it here expects
# it to be used, and would have their tables dropped somewhere else: say so, and stop.
if [ -n "${E2E_DATABASE_URL:-}" ]; then
    echo "E2E_DATABASE_URL is not read: this script empties its database, so it takes no address." >&2
    echo "Set E2E_DATABASE to sqlite, postgres, mysql or mariadb, and unset E2E_DATABASE_URL." >&2
    exit 1
fi

case "${E2E_DATABASE:-sqlite}" in
    sqlite)
        connection=sqlite
        url="sqlite://storage/app/e2e.sqlite?mode=rwc"
        ;;
    postgres)
        connection=postgres
        url="postgres://postgres@127.0.0.1:54771/content_e2e"
        ;;
    mysql)
        connection=mysql
        url="mysql://root@127.0.0.1:33771/content_e2e"
        ;;
    mariadb)
        connection=mariadb
        url="mariadb://root@127.0.0.1:33772/content_e2e"
        ;;
    *)
        echo "E2E_DATABASE is one of sqlite, postgres, mysql or mariadb: the servers of tests/databases.yml." >&2
        echo "This script empties its database, so it takes no address of anyone's choosing." >&2
        exit 1
        ;;
esac

# Built, and found where cargo says it built it.
bin=$(cd ../site && "$here/build.sh" content-site)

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
# How long a stop waits, in seconds: tests/concurrency.py tells the site to stop, and counts on this number.
SERVER_SHUTDOWN_TIMEOUT=4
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
