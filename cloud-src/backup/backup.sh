#!/bin/sh
# Nightly copies of the zWork database (docs/BACKUPS.md).
#
#   backup.sh         run forever: one copy now, then one a day at BACKUP_HOUR_UTC
#   backup.sh once    make one copy, send it off if set up, and exit
#
# Connection comes from the usual PGHOST / PGUSER / PGPASSWORD / PGDATABASE.
# A copy is kept only after pg_restore can read it back. Copies older than
# BACKUP_KEEP_DAYS are removed, but only after a newer copy succeeded, so a
# broken night never eats the good ones. With BACKUP_REMOTE set (an rclone
# remote such as offsite:zwork-backups) the copies also leave this server; a
# failed upload is retried every hour without making new copies.

DIR=${BACKUP_DIR:-/backups}
KEEP=${BACKUP_KEEP_DAYS:-14}
HOUR=${BACKUP_HOUR_UTC:-7}
REMOTE=${BACKUP_REMOTE:-}
DB=${PGDATABASE:-zwork_db}

log() { echo "$(date -u +%Y-%m-%dT%H:%M:%SZ) backup: $*"; }

case "$HOUR" in ''|*[!0-9]*) log "BACKUP_HOUR_UTC must be 0-23, not '$HOUR'"; exit 2 ;; esac
case "$KEEP" in ''|*[!0-9]*) log "BACKUP_KEEP_DAYS must be a whole number, not '$KEEP'"; exit 2 ;; esac
[ "$HOUR" -le 23 ] || { log "BACKUP_HOUR_UTC must be 0-23, not $HOUR"; exit 2; }
[ "$KEEP" -ge 1 ] || { log "BACKUP_KEEP_DAYS must be at least 1"; exit 2; }

# Dump, check it reads back, then drop copies older than KEEP days.
make_copy() {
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
    find "$DIR" -name "$DB-*.dump" -mtime +"$((KEEP - 1))" -exec rm -f {} \;
    # Leftovers from a run that was killed (not one running right now).
    find "$DIR" -name "*.part" -mmin +1440 -exec rm -f {} \;
}

# Send every local copy the remote doesn't have yet, then drop old ones there.
send_off() {
    [ -n "$REMOTE" ] || return 0
    if ! rclone copy "$DIR" "$REMOTE" --include "$DB-*.dump"; then
        log "FAILED: could not copy to $REMOTE (the copies on this server are kept)"
        return 1
    fi
    rclone delete --min-age "${KEEP}d" --include "$DB-*.dump" "$REMOTE" ||
        log "could not remove old copies from $REMOTE"
    log "copies are off this server at $REMOTE"
}

mark_ok() { date -u +%Y-%m-%dT%H:%M:%SZ >"$DIR/last-ok"; }

# Seconds from now until the next HOUR:00 UTC (a full day if it's that minute now).
until_next_run() {
    now=$(date -u +%s)
    wait=$(( (HOUR * 3600 - now % 86400 + 86400) % 86400 ))
    [ "$wait" -gt 0 ] || wait=86400
    echo "$wait"
}

case "${1:-loop}" in
    once)
        make_copy && send_off && mark_ok
        ;;
    loop)
        # Postgres may still be starting after a reboot.
        tries=0
        until pg_isready -q || [ "$tries" -ge 30 ]; do
            tries=$((tries + 1))
            sleep 2
        done
        next=0     # when the next copy is due; 0 means now
        unsent=0   # a copy was made but hasn't reached the remote yet
        while :; do
            now=$(date -u +%s)
            if [ "$now" -ge "$next" ]; then
                if make_copy; then
                    unsent=1
                    next=$((now + $(until_next_run)))
                else
                    log "trying again in an hour"
                    next=$((now + 3600))
                fi
            fi
            if [ "$unsent" = 1 ]; then
                if send_off; then
                    unsent=0
                    mark_ok
                else
                    log "trying the upload again in an hour"
                fi
            fi
            now=$(date -u +%s)
            wait=$((next - now))
            [ "$unsent" = 0 ] || [ "$wait" -le 3600 ] || wait=3600
            [ "$wait" -gt 0 ] || wait=1
            log "next check in $((wait / 3600))h $((wait % 3600 / 60))m"
            sleep "$wait"
        done
        ;;
    *)
        echo "usage: backup.sh [once]" >&2
        exit 2
        ;;
esac
