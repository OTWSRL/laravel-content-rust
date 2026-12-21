#!/bin/sh
# Starts the host application, with a fresh database and one test account for each role.
#
# It empties the database it runs on. So it runs on one of two and no other: its own SQLite file,
# or a database named content_e2e on the server that E2E_DATABASE_URL names, such as
# mysql://root@127.0.0.1:33069/content_e2e.
#
# Nothing else decides where the tables are dropped. The application reads its settings from the
# shell and from a .env file in the folder it is started in, so it is started in a folder of this
# script's own (e2e/.run) with a .env this script writes, and with none of the shell's variables.
# site/.env, which a developer may have pointed anywhere, is never read.
set -eu
cd "$(dirname "$0")"
here=$(pwd)
run="$here/.run"

if [ -n "${E2E_DATABASE_URL:-}" ]; then
    # scheme://who@where/content_e2e and nothing after it: a name check that a query string or a
    # second path could talk its way past is no check.
    rest="${E2E_DATABASE_URL#*://}"
    # Nor a space, a line break or any other character that isn't printed: the address is written
    # into a settings file, where a line break would start a setting of its own.
    case "$E2E_DATABASE_URL" in
        *"?"* | *"#"* | *[![:graph:]]*) rest= ;;
    esac
    case "$rest" in
        */*/* | "") name= ;;
        */content_e2e) name=content_e2e ;;
        *) name= ;;
    esac
    if [ "$name" != content_e2e ] || [ "$rest" = "$E2E_DATABASE_URL" ]; then
        echo "E2E_DATABASE_URL must be scheme://user@host:port/content_e2e, with nothing after the name." >&2
        echo "This script empties its database, so it only runs on one named content_e2e." >&2
        exit 1
    fi
    url="$E2E_DATABASE_URL"
    # The URL's scheme is the connection's name.
    connection="${E2E_DATABASE_URL%%://*}"
else
    url="sqlite://storage/app/e2e.sqlite?mode=rwc"
    connection=sqlite
fi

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
