# Same Postgres version as the database, so pg_dump matches the server.
FROM postgres:15-alpine
RUN apk add --no-cache rclone
COPY backup.sh restore.sh /usr/local/bin/
ENTRYPOINT ["/usr/local/bin/backup.sh"]
