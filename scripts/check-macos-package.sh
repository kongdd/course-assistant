#!/bin/sh
# Non-privileged/package read-back test. No install, host TUN, changes to trust or sudo.
set -eu
[ "$#" -eq 2 ] || { echo 'usage: check-macos-package.sh PACKAGE CLASSROOM (course-cli beside classroom)' >&2; exit 2; }
pkg=$1; backend=$2; t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
/usr/sbin/pkgutil --expand-full "$pkg" "$t/readback"
p="$t/readback/student.pkg/Payload"
arch=$(/usr/bin/lipo -archs "$p/join")
if [ "$arch" != "$(/usr/bin/uname -m)" ]; then
    echo 'Package is not native to this test Mac; no runtime result.' >&2
    exit 2
fi
if "$p/Join Course.command" >"$t/refusal" 2>&1; then exit 1; fi
grep -q '不从下载目录启动' "$t/refusal"
printf '%s\n' 'PASS: extracted Finder entry refused to elevate outside the installed location.'
# Classroom and agent are separate test controls, never installer payload.
cp "$backend" "$(dirname "$backend")/course-cli" "$p/"
PATH="$p:$PATH" python3 "$(dirname "$0")/check-https.py" "$p/classroom"
