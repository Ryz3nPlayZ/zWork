#!/bin/sh
# Load a database copy into a SEPARATE database, never the live one
# (docs/BACKUPS.md).
#
#   restore.sh check          load the newest copy into a scratch database,
#                             print row counts, then drop the scratch database
#   restore.sh FILE [NAME]    load FILE into a new database NAME
#                             (default zwork_restore) and keep it
#
# Connection comes from PGHOST / PGUSER / PGPASSWORD; PGDATABASE is the live
# database, which this script only reads from to pick a template.

DIR=${BACKUP_DIR:-/backups}
LIVE=${PGDATABASE:-zwork_db}

fail() { echo "restore: $*" >&2; exit 1; }

load() { # FILE NAME
    case "$2" in *[!a-z0-9_]*|"") fail "use only a-z, 0-9 and _ in the database name" ;; esac
    [ "$2" != "$LIVE" ] || fail "refusing to load into the live database $LIVE"
    exists=$(psql -d postgres -tAc "SELECT 1 FROM pg_database WHERE datname = '$2'") ||
        fail "can't reach the database server"
    [ -z "$exists" ] || fail "database $2 already exists; pick another name or drop it first"
    createdb -T template0 "$2" || fail "could not create database $2"
    pg_restore --no-owner --exit-on-error -d "$2" "$1" || fail "could not load $1 into $2"
    echo "restore: loaded $1 into $2"
    # Row counts from count(*): pg_stat numbers lag right after a load.
    psql -d "$2" -tA -c "
        SELECT format('SELECT %L AS t, count(*) FROM %I.%I', tablename, schemaname, tablename)
        FROM pg_tables WHERE schemaname NOT IN ('pg_catalog', 'information_schema')
        ORDER BY tablename" |
        while read -r q; do psql -d "$2" -tA -F ': ' -c "$q"; done
}

case "${1:-}" in
    check)
        newest=$(ls -1 "$DIR"/"$LIVE"-*.dump 2>/dev/null | sort | tail -n 1)
        [ -n "$newest" ] || fail "no copies in $DIR yet"
        name="zwork_restore_check_$$"
        # Drop the scratch database whether or not the load worked.
        trap 'dropdb --if-exists "$name"' EXIT
        load "$newest" "$name"
        echo "restore: the newest copy loads; $name is removed now"
        ;;
    ""|-h|--help)
        echo "usage: restore.sh check | restore.sh FILE [NAME]" >&2
        exit 2
        ;;
    *)
        [ -f "$1" ] || fail "no such file: $1"
        load "$1" "${2:-zwork_restore}"
        ;;
esac
