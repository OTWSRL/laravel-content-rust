#!/bin/sh
# Checks the look ./test-all.sh takes at Cargo.lock before it builds anything:
# ./tests/framework.sh
#
# The lock file has to hold the framework, `laravel-rust`, in exactly one version. This runs the
# script's own function, taken from its text, on lock files of its own: one version is accepted,
# two are refused with the command that puts it right, and so is a lock file with none. A
# package whose name only begins like the framework's is not counted.
set -eu
unset CDPATH
cd "$(dirname "$0")/.."
eval "$(sed -n '/^one_framework() {/,/^}/p' test-all.sh)"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT TERM

# Writes a lock file <name> that holds the framework in each of the versions that follow, and
# one package beside it whose name begins the same way.
lock() {
    file=$work/$1
    shift
    printf '[[package]]\nname = "laravel-rust-database"\nversion = "0.3.9"\n\n' > "$file"
    for version in "$@"; do
        printf '[[package]]\nname = "laravel-rust"\nversion = "%s"\n\n' "$version" >> "$file"
    done
}
fail() {
    echo "tests/framework.sh: $1" >&2
    exit 1
}

lock one 0.4.0
if ! (one_framework "$work/one") 2> "$work/said"; then
    fail "a lock file with one version of the framework was refused: $(cat "$work/said")"
fi
[ ! -s "$work/said" ] || fail "an accepted lock file was answered with: $(cat "$work/said")"

lock two 0.4.0 0.5.0
if (one_framework "$work/two") 2> "$work/said"; then
    fail "a lock file with two versions of the framework was accepted"
fi
grep -q 'in 2 versions (0.4.0 0.5.0)' "$work/said" || fail "two versions were refused without naming them: $(cat "$work/said")"
grep -q 'cargo update -p laravel-rust@0.5.0 --precise 0.4.0' "$work/said" \
    || fail "two versions were refused without the command that puts it right: $(cat "$work/said")"

lock none
if (one_framework "$work/none") 2> "$work/said"; then
    fail "a lock file without the framework was accepted"
fi
grep -q 'in 0 versions' "$work/said" || fail "no version was refused with: $(cat "$work/said")"

# The lock file of this repository, as it is committed.
(one_framework Cargo.lock) || fail "this repository's own Cargo.lock was refused"
echo "The lock file is looked at as it should be: one framework, or the run stops."
