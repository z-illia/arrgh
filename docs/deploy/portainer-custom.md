# Portainer upgrade to ARRgh 1.5.5-custom.1

Use [docker-compose.portainer.yml](../../docker-compose.portainer.yml) to update the
existing `argh-manga` stack on a Docker Standalone endpoint. The Compose defaults
match the existing `/mnt/appdata/arrgh:/data` bind mount and
`argh-manga_plugin_community_bundles:/community-bundles` volume. Check the
currently deployed mounts and host port in Portainer. Set `ARRGH_DATA_PATH`,
`ARRGH_PLUGIN_VOLUME` and `ARRGH_PORT` only if your installation differs.

## Backup

1. Record the deployed stack YAML, image digests and existing environment
   variables. Keep any secrets in the existing Portainer environment or your
   secret store.
2. Stop ARRgh to quiesce SQLite and its WAL. Stop Plugin Host while taking the
   bundle-volume snapshot so there is no concurrent installation or update.
3. Back up the complete host data directory, including `arrgh.db`, any
   `arrgh.db-wal` and `arrgh.db-shm` files, downloads and covers. Back up the
   external community bundle volume separately. Keep both snapshots outside
   their source paths.
4. Verify the backup contains the database and `comx.js`. The installed
   Com-X 0.4.0 bundle checked for this release has SHA-256
   `6233cfdb383d6139e27406d47ce318e232159918e62285d4bd34017b3478e231`.

## Update

1. In Portainer, open the existing stack, replace its Compose definition with
   the release file and retain its environment variables, including
   `JWT_SECRET` if already set. Keep the current host port and mounts.
2. Use the release tag or set `ARRGH_IMAGE` to the verified
   `ghcr.io/z-illia/arrgh@sha256:…` reference from the release asset. For a
   private GHCR package, configure a GHCR registry login with pull access in
   Portainer before deploying.
3. Select **Update the stack**. The app applies SQLite migrations 0006 and
   0007 on startup. The same bind mount contains the database, metadata,
   preferences, reading progress and downloaded files. The external plugin
   volume retains the existing Com-X installation. Plugin Host and
   CloakBrowser use prebuilt images pinned by digest.
4. Verify the version under Settings or `/api/version`, then open the library
   and a downloaded chapter. Confirm Com-X 0.4.0 remains listed and that the
   interface and metadata language settings can be changed independently.

## Roll back

1. Stop the upgraded ARRgh before changing files or switching images.
2. Keep a separate copy of the upgraded SQLite database, including WAL files
   if present. Restore the **pre-upgrade** SQLite snapshot in the original
   data directory. Migrations 0006 and 0007 are recorded in SQLite, so the
   upstream 1.5.5 image requires its pre-upgrade database.
3. Restore the previous stack definition and previous image digests. The
   ARRgh image previously used on the reference host was
   `ghcr.io/t2vi/arrgh@sha256:188a96e6de06b0a41b0c372dbfb5afb9cdb13dfbe9c0a658cbf3405687c012b0`.
   Keep the same bind mount and plugin volume. Restore the bundle snapshot
   only if the contents changed. Preserve downloaded files created since
   the upgrade if you need them later.
4. Start the stack and confirm the library and reading progress match the
   restored SQLite snapshot.
