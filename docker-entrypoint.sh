#!/bin/sh
# Development entrypoint.
#
# Named volumes (target/, the cargo registry) are created root-owned, but the
# process inside runs as the host user so that anything it writes into the bind
# mount stays owned by you. Each mountpoint therefore has to be handed over
# before privileges are dropped, or the first build fails with EACCES trying to
# create /app/target.
#
# Services declare what they need via DEV_CHOWN_PATHS (space-separated).
set -e

for path in ${DEV_CHOWN_PATHS:-}; do
    mkdir -p "$path" 2>/dev/null || true
    [ -e "$path" ] || continue
    # Skip the recursive chown when ownership is already correct — on a
    # populated target/ that walk is a lot of files on every container start.
    if [ "$(stat -c '%u' "$path")" != "${DEV_UID}" ]; then
        chown -R "${DEV_UID}:${DEV_GID}" "$path" 2>/dev/null || true
    fi
done

exec gosu "${DEV_UID}:${DEV_GID}" "$@"
