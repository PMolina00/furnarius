# Configuration

Furnarius is configured through environment variables. The installer writes them to
`/etc/furnarius/furnarius.env` (restart the service after editing it: `systemctl restart furnarius`).

| Variable | Default | Description |
|---|---|---|
| `BIND_ADDRESS` | `127.0.0.1` | IP address the panel listens on. By default only the machine itself. With `0.0.0.0` or `::` it listens on every interface and Furnarius warns at startup that it is serving plain HTTP without TLS: only do this behind an [HTTPS reverse proxy](#https-with-a-reverse-proxy) or on a trusted network. |
| `PORT` | `8080` | HTTP port of the panel. |
| `DATABASE_URL` | `sqlite:data/furnarius.db` | SQLite database. |
| `TEMPLATES_DIR` | `templates` | Folder with the YAML game templates. |
| `JWT_SECRET` | generated | Key that signs sessions, at least 32 bytes (for example `openssl rand -hex 32`). If unset, a random one is generated on first start and stored in `data/jwt_secret` (`0600` on Linux; on Windows it inherits the permissions of the `data/` folder). If it is shorter than 32 bytes, or if `data/jwt_secret` is empty or damaged, Furnarius refuses to start. |
| `ADMIN_PASSWORD` | random | Password of `admin` on first start (optional, 12–128 characters; if shorter, Furnarius refuses to start even if `admin` already exists, so remove it from the environment once the account exists). |
| `RUST_LOG` | `furnarius=info` | Log level. |

On startup Furnarius applies pending migrations from `migrations/` to the existing database without losing data.
It refuses to start if the database was upgraded by a newer Furnarius version or if an already published migration
was modified. There is no downgrade path, so back up `data/` before upgrading. For contributors: a published
migration is never edited; schema changes go into a new file with the next number.

## Runtime files

`stop` and `status` talk to the daemon through a local control channel (Unix socket `data/furnarius.sock` on
Linux, a named pipe on Windows) authenticated with a token stored in `data/furnarius.control`; no external
processes (`kill`, `taskkill`) are spawned. Only one daemon can run per working directory.

## Reaching the panel

The panel listens on loopback only. Do not open its port in the firewall: it speaks unencrypted HTTP and controls
Docker, which is root-equivalent. To reach it:

* **SSH tunnel** (simplest): `ssh -L 8080:127.0.0.1:8080 user@your-server` and open `http://localhost:8080`
  on your computer.
* **Permanent access:** an HTTPS reverse proxy in front of the panel (below).

What you do need to open in the firewall are the ports of each game. On Oracle Cloud they must be opened in two
places: the VCN security list and the `iptables` rules of the Ubuntu image itself.

## HTTPS with a reverse proxy

Furnarius does not implement TLS: it serves HTTP on `BIND_ADDRESS:PORT` (by default `127.0.0.1:8080`). To use it
permanently from another machine, keep the panel on loopback and put a reverse proxy that terminates HTTPS in front
of it. The proxy must also forward the console WebSockets (`/api/ws/…`).

**Caddy** (obtains and renews the certificate itself; needs a domain pointing at the server and ports 80/443 open):

```caddyfile
panel.example.com {
    reverse_proxy 127.0.0.1:8080
    header Strict-Transport-Security "max-age=31536000"
}
```

**nginx** (with an already issued certificate, for example from `certbot`):

```nginx
server {
    listen 443 ssl;
    server_name panel.example.com;
    ssl_certificate     /etc/letsencrypt/live/panel.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/panel.example.com/privkey.pem;
    add_header Strict-Transport-Security "max-age=31536000" always;

    location / {
        proxy_pass http://127.0.0.1:8080;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_set_header Host $host;
        proxy_read_timeout 1h;
    }
}
```

Notes:

* Do not open the panel port (8080) in the firewall, only the proxy's 443.
* Behind the proxy, the login rate limit sees every client with the proxy's address (see
  [Security](../README.md#security)).
* Docker publishes game ports with its own `iptables` rules that **bypass UFW**; review which ports you assign to
  each server.
* Alternatives without a public domain: the SSH tunnel above or a VPN (WireGuard, Tailscale).
