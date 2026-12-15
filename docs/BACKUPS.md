# Database backups

The cloud database (accounts, plans, usage, Better Auth sessions) lives in the
`postgres` service's `pg_data` volume. The `db_backup` service in
`cloud-src/docker-compose.yml` makes a copy of it every day.

## What it does

- Once at start, then every day at `BACKUP_HOUR_UTC` (default 07:00 UTC, about
  2 AM Eastern), it runs `pg_dump` and saves `zwork_db-YYYYMMDD-HHMMSS.dump` in
  the `pg_backups` volume.
- A copy is kept only after `pg_restore --list` reads it back.
- Copies older than `BACKUP_KEEP_DAYS` (default 14) are removed, but only right
  after a newer copy succeeded. A run of failed nights never deletes good copies.
- A failed copy is tried again an hour later.
- With `BACKUP_REMOTE` set, the copies are also sent off the server with
  rclone, and old copies there follow the same 14-day rule. If the upload
  fails (an expired key, a deleted bucket), it's retried every hour without
  making new copies, and any copies it missed go up once it works again.
- The container reports `unhealthy` in `docker compose ps` when no copy has
  been made (and, if set up, sent off) for 26 hours.

## Until there's an off-site bucket

Copies on the same server protect against a bad migration, a wrong `DELETE`
or a broken upgrade. They don't protect against losing the server or its disk.
For that, set up a bucket (Backblaze B2 and Cloudflare R2 both cost cents a
month at this size) and add to the server's `.env`:

```bash
BACKUP_REMOTE=offsite:your-bucket/zwork-db
RCLONE_CONFIG_OFFSITE_PROVIDER=Cloudflare        # or Other for B2
RCLONE_CONFIG_OFFSITE_ENDPOINT=https://<account>.r2.cloudflarestorage.com
RCLONE_CONFIG_OFFSITE_ACCESS_KEY_ID=...
RCLONE_CONFIG_OFFSITE_SECRET_ACCESS_KEY=...
```

Give the key access to that one bucket only, keep the bucket private, and turn
on the provider's object versioning or lock if it has one, so a stolen key
can't wipe the copies. The copies hold user emails and session data.

## Deploy

```bash
cd ~/cloud
sudo docker compose build db_backup
sudo docker compose up -d --no-deps db_backup
sudo docker compose logs db_backup      # should say "saved /backups/zwork_db-…"
```

It only reads from the database, and adding it doesn't restart anything else.

## Check that a copy can be restored

Do this after the first deploy and then once a month:

```bash
sudo docker compose exec db_backup restore.sh check
```

It loads the newest copy into a scratch database, prints each table's row
count, and drops the scratch database. The live `zwork_db` is never touched.

## Restore for real

1. Load the copy into a new database and look at it:
   ```bash
   sudo docker compose exec db_backup ls /backups
   sudo docker compose exec db_backup restore.sh /backups/zwork_db-20261215-070000.dump zwork_restore
   ```
2. Stop everything that connects to the database:
   `sudo docker compose stop axum_api better_auth db_backup`.
3. Swap names in psql (`sudo docker compose exec postgres psql -U zwork -d postgres`).
   The rename fails while anything is still connected to `zwork_db`.
   ```sql
   ALTER DATABASE zwork_db RENAME TO zwork_db_broken;
   ALTER DATABASE zwork_restore RENAME TO zwork_db;
   ```
4. Start them again: `sudo docker compose up -d axum_api better_auth db_backup`.
5. Keep `zwork_db_broken` until you're sure, then drop it.

From an off-site copy, first download it into the volume:
`sudo docker compose exec db_backup rclone copy offsite:your-bucket/zwork-db/<file> /backups`.
