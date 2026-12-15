#!/bin/sh
# Nightly copies of the zWork database (docs/BACKUPS.md).
#
#   backup.sh         run forever: one copy now, then one a day at BACKUP_HOUR_UTC
#   backup.sh once    make one copy and exit
#
# Connection comes from the usual PGHOST / PGUSER / PGPASSWORD / PGDATABASE.
# A copy is kept only after pg_restore can read it back. Copies older than
# BACKUP_KEEP_DAYS are removed, but only after a newer copy succeeded, so a
# broken night never eats the good ones. With BACKUP_REMOTE set (an rclone
# remote such as offsite:zwork-backups) each copy also leaves this server.

DIR=${BACKUP_DIR:-/backups}
KEEP=${BACKUP_KEEP_DAYS:-14}
HOUR=${BACKUP_HOUR_UTC:-7}
REMOTE=${BACKUP_REMOTE:-}
DB=${PGDATABASE:-zwork_db}

log() { echo "$(date -u +%Y-%m-%dT%H:%M:%SZ) backup: $*"; }

backup_once() {
    mkdir -p "$DIR" || return 1
    stamp=$(date -u +%Y%m%d-%H%M%S)
    out="$DIR/$DB-$stamp.dump"
    part="$out.part"
    if ! pg_dump --format=custom --no-owner --file="$part" "$DB"; then
        rm -f "$part"
        log "FAILED: pg_dump could not copy $DB"
        return 1
    fi
    if ! pg_restore --list "$part" >/dev/null; then
        rm -f "$part"
        log "FAILED: the copy of $DB can't be read back"
        return 1
    fi
    mv "$part" "$out" || return 1
    log "saved $out ($(du -h "$out" | cut -f1))"

    if [ -n "$REMOTE" ]; then
        if rclone copy "$out" "$REMOTE"; then
            rclone delete --min-age "${KEEP}d" --include "$DB-*.dump" "$REMOTE" ||
                log "could not remove old copies from $REMOTE"
            log "copied off this server to $REMOTE"
        else
            log "FAILED: could not copy to $REMOTE (the copy on this server is kept)"
            return 1
        fi
    fi

    find "$DIR" -name "$DB-*.dump" -mtime +"$KEEP" -exec rm -f {} \;
    find "$DIR" -name "*.part" -exec rm -f {} \;
    date -u +%Y-%m-%dT%H:%M:%SZ >"$DIR/last-ok"
}

# Seconds from now until the next HOUR:00 UTC (a full day if it's that minute now).
until_next_run() {
    now=$(date -u +%s)
    wait=$(( (HOUR * 3600 - now % 86400 + 86400) % 86400 ))
    [ "$wait" -gt 0 ] || wait=86400
    echo "$wait"
}

case "${1:-loop}" in
    once)
        backup_once
        ;;
    loop)
        # Postgres may still be starting after a reboot.
        tries=0
        until pg_isready -q || [ "$tries" -ge 30 ]; do
            tries=$((tries + 1))
            sleep 2
        done
        while :; do
            if ! backup_once; then
                log "trying again in an hour"
                sleep 3600
                continue
            fi
            wait=$(until_next_run)
            log "next copy in $((wait / 3600))h $((wait % 3600 / 60))m"
            sleep "$wait"
        done
        ;;
    *)
        echo "usage: backup.sh [once]" >&2
        exit 2
        ;;
esac
