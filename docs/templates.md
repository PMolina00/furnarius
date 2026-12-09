# Game templates

Every game is a YAML file in `templates/`; adding a game never requires recompiling the core. A shortened
example based on `templates/valheim.yaml`:

```yaml
id: "valheim"
name: "Valheim Dedicated Server"
category: "Survival"
architecture_native: "x86_64"
images:
  # Version and digest pinned: update the tag and the digest together
  amd64: "ghcr.io/community-valheim-tools/valheim-server:1.4.0@sha256:f3ccde9a…"
  arm64: "ghcr.io/community-valheim-tools/valheim-server:1.4.0@sha256:f3ccde9a…"
emulation:
  required_on_arm64: true
  layer: "fex-emu"
  tso_enabled: false            # Relaxed TSO: better performance under emulation
ports:
  - port: 2456
    protocol: "udp"
  - port: 2457                  # Steam query
    protocol: "udp"
environment:
  SERVER_NAME:
    default: "My Valheim Server"
    required: true
  SERVER_PASS:
    description: "Server password (at least 5 characters)"
    required: true               # No `default`: the user must provide it when deploying
    min_length: 5                # Minimum length in characters (1–256)
    secret: true                 # The UI hides the value while typing
  PUID:
    default: "1000"              # `default` is optional (empty when omitted)
    description: "User id the game processes run as"
stop_timeout_secs: 120         # Grace period when stopping (1–300, default 15)
resources:
  default_memory_mb: 4096
  min_memory_mb: 2048
  cpu_shares: 2048
  pids_limit: 1024             # Maximum processes/threads (128–32768, default 1024)
log_parser:
  ready_pattern: "Game server connected"
security:
  extra_capabilities: []        # Optional: NET_BIND_SERVICE, AUDIT_WRITE or SYS_CHROOT
```

## Images

An image may include a registry with a port (`registry:5000/team/game:1.2`) and may be pinned by digest
(`image@sha256:…`). If the image is not present locally it is pulled (GHCR, Docker Hub) before the container is
created; a pull is limited to 15 minutes.

## Ports

The port chosen when deploying is the host port for the template's first port; Docker forwards it to the port the
template declares, which is the one the image listens on. Additional ports keep the same offset: Valheim deployed
on `2466` publishes `2466/udp → 2456` and `2467/udp → 2457`. Every template must declare at least one port, and
`protocol` must be `tcp` or `udp`. A host port cannot be used by another server: the deploy is rejected with HTTP
409, whatever the protocol.

## Isolation

Every container is created without privileged mode, without host network or host PID and without mounting the
Docker socket. All capabilities are dropped except `CHOWN`, `DAC_OVERRIDE`, `FOWNER`, `FSETID`, `KILL`, `SETGID`
and `SETUID` (the images start as root to fix the ownership of their data; the Minecraft image then switches to an
unprivileged user, and the Valheim image, with `PUID`/`PGID` `1000`, runs the game processes unprivileged).
`no-new-privileges` is set and the number of processes is limited by `resources.pids_limit`. A template may only
request `NET_BIND_SERVICE`, `AUDIT_WRITE` or `SYS_CHROOT` in `security.extra_capabilities`; any other value makes
the template invalid. Containers created by earlier versions keep their settings until they are redeployed.

## Environment variables

`default` is optional; a `required` variable without a `default` must be provided by the user when deploying (the
wizard asks for it in the "Game" step, labelled «Juego» while the UI is Spanish-only). `min_length` is validated by the server, in characters, and `secret` only
tells the UI to hide the value. `agreement_url` (an `https://` link) marks the variable as the acceptance of a
third-party agreement, such as a game EULA: the wizard shows it as an unticked checkbox linking to the agreement,
and the server only accepts the deploy if the user explicitly sends `TRUE` (a template `default` never counts as
acceptance).

`stop_timeout_secs` is how long Docker waits after `SIGTERM` before killing the container; it is also stored on the
container, and stop or restart requests wait that long plus 30 seconds. Templates already copied into `templates/`
and existing containers keep their previous values; update the template by hand or redeploy.

## Minecraft EULA

The Minecraft template does not accept the [Minecraft EULA](https://www.minecraft.net/en-us/eula) for you: when
deploying you have to read it and tick the acceptance checkbox. If you have an older copy of
`templates/minecraft-paper.yaml` (with `EULA` and `default: "TRUE"`), replace it with the new one. Furnarius does
not download or redistribute games: the third-party images download them when they start, and whoever operates the
server is responsible for complying with the license of each game and image.

## Deleting a server

If Docker cannot remove the container, the server is not deleted and the error is shown (retry once Docker
answers). If saving a freshly deployed server fails, its container is removed so it does not keep ports busy.

The delete dialog offers an "Also delete world data" checkbox («Borrar también los datos del mundo»), unticked by default. Without it, the container is
removed but its anonymous Docker volumes (where images such as Minecraft keep the world, usually under
`/var/lib/docker/volumes/<id>/_data`) are kept. With it, they are removed together with the container and the action
is permanent; if the container no longer existed in Docker there is nothing to delete that way and the UI says so.
Furnarius creates no named volumes or host mounts, so this option only affects the container's anonymous volumes.

To list a server's volumes before deleting it (`<8 hex>` are the first 8 characters of the server UUID):

```bash
docker inspect furnarius-<8 hex> --format '{{range .Mounts}}{{.Name}} {{.Destination}}{{"\n"}}{{end}}'
```

To clean up by hand the data left after deleting without the checkbox, list orphaned volumes with
`docker volume ls -f dangling=true` and remove the right one with `docker volume rm <name>`. Avoid
`docker volume prune`: it also removes unused volumes that belong to other applications.
