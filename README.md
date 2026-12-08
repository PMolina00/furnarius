# 🐦 Furnarius

> **Ultra-lightweight, multi-arch game server manager and control panel** compiled as a single static binary in Rust with an embedded Preact SPA.

[![CI](https://github.com/PMolina00/furnarius/actions/workflows/ci.yml/badge.svg)](https://github.com/PMolina00/furnarius/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/License-Apache%202.0-blue.svg)](LICENSE)
[![Rust Version](https://img.shields.io/badge/Rust-1.80%2B-orange.svg?logo=rust)](https://www.rust-lang.org/)
[![Preact](https://img.shields.io/badge/Frontend-Preact%20%2B%20Vite%20%2B%20TS-673ab7.svg?logo=preact)](https://preactjs.com/)
[![Docker API](https://img.shields.io/badge/Docker-Bollard%20(Zero%20CLI)-2496ed.svg?logo=docker)](https://github.com/fussybeaver/bollard)
[![Architecture](https://img.shields.io/badge/Arch-x86__64%20%7C%20AArch64-blue.svg)](#-requisitos-previos)

> [!WARNING]
> **Proyecto en etapa temprana (pre-1.0).** Todavía no está listo para exponerse a internet. Revisa [Seguridad](#-seguridad) y la [Hoja de ruta](#️-hoja-de-ruta) antes de usarlo en un servidor real.

---

## 📋 Tabla de Contenidos

- [Descripción General](#-descripción-general)
- [Características Principales](#-características-principales)
- [Arquitectura del Proyecto](#️-arquitectura-del-proyecto)
- [Requisitos Previos](#-requisitos-previos)
- [Instalación en Linux (una línea)](#-instalación-en-linux-una-línea)
- [Guía Rápida de Uso](#-guía-rápida-de-uso)
- [Configuración](#️-configuración)
- [HTTPS con reverse proxy](#-https-con-reverse-proxy)
- [Compilación desde el Código Fuente](#️-compilación-desde-el-código-fuente)
- [Ejecución de la Suite de Pruebas](#-ejecución-de-la-suite-de-pruebas)
- [Sistema de Plantillas de Juegos](#-sistema-de-plantillas-de-juegos)
- [Cómo Contribuir](#-cómo-contribuir)
- [Código Generado o Asistido por IA](#-código-generado-o-asistido-por-ia)
- [Contributing (English)](#contributing)
- [AI policy (English)](#ai-policy)
- [Seguridad](#-seguridad)
- [Hoja de Ruta](#️-hoja-de-ruta)
- [Licencia](#-licencia)

---

## 🎯 Descripción General

**Furnarius** es un panel y gestor de servidores de videojuegos (alternativa ultraligera a Pterodactyl, PufferPanel o AMP), diseñado con una obsesión por:

1. **Rendimiento extremo y consumo mínimo:** menos de **20 MB de RAM en reposo** y un único binario autocontenido.
2. **Cero dependencias en producción:** la interfaz web (Preact + TypeScript + Vite) se embebe en el ejecutable con `rust-embed`. No requiere Node.js, Nginx ni servidores web externos.
3. **Comunicación pura con Docker (cero shell):** toda interacción con contenedores e imágenes pasa por la API del Docker Engine mediante `bollard`. Está prohibido invocar comandos como `docker run`.
4. **Compatibilidad entre arquitecturas:** detecta el procesador (`x86_64` o `aarch64`) y, para juegos x86 en servidores ARM, inyectará una capa de emulación (FEX-Emu) con control del modelo de memoria TSO. *En desarrollo:* hoy se detecta la arquitectura y se elige la imagen de la plantilla para cada una; la inyección de FEX-Emu todavía no está implementada.

> **¿Por qué "Furnarius"?** *Furnarius* es el género del hornero, un ave sudamericana, muy querida en Argentina, que construye con barro nidos sólidos con forma de horno. Así queremos que sea este proyecto: liviano, resistente y hecho para darle un buen hogar a cada servidor.
>
> **Nombre anterior:** hasta diciembre de 2026 el proyecto se llamó **Hornero** (repositorio `PMolina00/hornero`). Se renombró antes de su publicación para evitar confusiones con otros proyectos que usan ese nombre; el binario, las rutas (`/etc/furnarius`, `/var/lib/furnarius`), el servicio de systemd y las variables `FURNARIUS_*` cambiaron en consecuencia.

---

## ✨ Características Principales

* 🚀 **Binario estático único:** un solo ejecutable, sin librerías dinámicas ni runtimes externos.
* 👻 **Modo demonio:** se ejecuta en segundo plano (`--daemon` / `start`) y se gestiona con `status` y `stop`.
* 🔑 **Autenticación:** contraseñas con **Argon2id** (en `spawn_blocking` para no frenar el runtime async) y sesiones con **JWT** que expiran a las 24 h. Toda la API requiere sesión salvo `/api/health` (solo devuelve el estado; consulta Docker con un límite de 2 s y cachea el resultado 5 s) y `/api/auth/login`. Las rutas `/api/...` desconocidas devuelven un 404 en JSON.
* 🛡️ **Contraseña de primer uso y reseteo por CLI:** en el primer inicio se genera una clave aleatoria que no se muestra en consola: se guarda en `data/initial_credentials.txt`, legible solo por tu usuario. `furnarius reset-password` permite recuperar el acceso.
* 👥 **Roles:**
  * `admin`: acceso total, incluida la gestión de usuarios.
  * `editor`: despliega, inicia, detiene y reinicia servidores, usa la consola y ve las plantillas y la información del sistema. No puede eliminar servidores, recargar plantillas ni gestionar usuarios.
  * El servidor comprueba el rol en cada petición leyéndolo de la base de datos: borrar o degradar a un usuario surte efecto de inmediato, aunque su sesión siga abierta.
* 📥 **Auto-pull de imágenes:** si la imagen de la plantilla no existe localmente, se descarga del registro (GHCR, Docker Hub) antes de crear el contenedor.
* 📊 **Límites de recursos estrictos:** cada contenedor se crea con límite duro de RAM y `cpu_shares`.
* ⚡ **Consola en vivo por WebSocket:** logs en streaming binario con heartbeat (detección de conexiones caídas en ambos extremos) y reconexión automática; si el servidor se detiene, la consola lo indica y ofrece reconectar. Los comandos que escribes se envían a la entrada estándar (stdin) del juego (máx. 2048 bytes); los juegos que no leen stdin (p. ej. Valheim) los ignoran.
* 🔄 **Estado sincronizado con Docker en tiempo real** mediante su flujo de eventos (sin *polling*): si un contenedor se cae, se reinicia o lo detienes fuera de Furnarius, el panel lo refleja; se guarda el código de salida y un fallo se muestra como «Error (código N)».
* 📦 **Motor de plantillas agnóstico:** cada juego se define en un YAML dentro de `templates/`, sin recompilar el núcleo.
* 🖥️ **Panel web moderno:** tema oscuro, navegación lateral, estados claros, filtros y vista móvil.

---

## 🏛️ Arquitectura del Proyecto

```text
furnarius/
├── Cargo.toml                    # Paquete Rust y dependencias
├── migrations/                   # Migraciones SQL versionadas (se aplican al iniciar)
├── src/                          # Backend en Rust
│   ├── main.rs                   # Entrypoint, CLI, modo demonio y apagado limpio
│   ├── arch/                     # Detección de arquitectura (x86_64 / aarch64)
│   ├── auth/                     # Argon2id, JWT y endpoints de usuarios
│   ├── db/                       # SQLite embebido con SQLx
│   ├── docker/                   # Ciclo de vida de contenedores con Bollard
│   ├── error.rs                  # Errores tipados (thiserror)
│   ├── server/                   # Router Axum y servido de la SPA embebida
│   ├── servers/                  # Endpoints de instancias de juego y sincronización de estado con Docker
│   ├── templates/                # Carga y resolución de plantillas YAML
│   └── ws/                       # Consola en vivo por WebSocket
├── ui/                           # Frontend SPA en Preact
│   ├── tailwind.config.js        # Tokens del sistema de diseño
│   └── src/
│       ├── App.tsx               # Layout y rutas
│       ├── api.ts                # Cliente REST tipado
│       ├── state.ts              # Estado global con @preact/signals
│       ├── components/           # Componentes compartidos (tabla, modales, badges…)
│       └── pages/                # Servidores, Plantillas, Usuarios, Cuenta, Sistema
├── templates/                    # Plantillas de juegos (Minecraft Paper, Valheim)
├── scripts/test_e2e.ps1          # Pruebas End-to-End
├── .github/                      # CI, Dependabot, plantillas de PR e issues, CODEOWNERS
├── rules.md                      # Reglas de ingeniería y política de IA (obligatorio)
├── AGENTS.md / CLAUDE.md         # Puentes para que las herramientas de IA lean rules.md
├── SECURITY.md                   # Cómo reportar vulnerabilidades
├── CODE_OF_CONDUCT.md            # Código de conducta
└── LICENSE / NOTICE              # Apache License 2.0
```

---

## 📦 Requisitos Previos

1. **Docker Engine o Docker Desktop**
   * Windows: Docker Desktop con backend WSL2 (Named Pipe `//./pipe/docker_engine`).
   * Linux: Docker CE con acceso al socket `/var/run/docker.sock`.
2. **Para compilar (solo desarrollo)**
   * **Rust 1.80+** con `cargo`.
   * **Node.js 20+** y **npm**.
   * **PowerShell 7+ (`pwsh`)** para la suite E2E.

---

## 📥 Instalación en Linux (una línea)

En Ubuntu o Debian con systemd, en `x86_64` o `aarch64` (por ejemplo, Oracle Cloud Ampere):

```bash
curl -fsSL https://github.com/PMolina00/furnarius/releases/latest/download/install.sh | sudo sh
# Una versión concreta o una pre-release:
curl -fsSL https://github.com/PMolina00/furnarius/releases/download/v0.2.0-rc.1/install.sh | sudo FURNARIUS_VERSION=v0.2.0-rc.1 sh
```

El instalador:

1. Instala Docker Engine desde el repositorio apt oficial de Docker, si no está instalado.
2. Crea el usuario de sistema `furnarius` y lo agrega al grupo `docker`. **Ese grupo equivale a acceso root al host.**
3. Descarga el binario estático de tu arquitectura y verifica su SHA-256 contra `SHA256SUMS`.
4. Copia las plantillas a `/usr/share/furnarius/templates`. La configuración queda en `/etc/furnarius/furnarius.env` (permisos `0640`) y los datos en `/var/lib/furnarius`.
5. Instala y arranca el servicio `furnarius` de systemd, con endurecimiento: `NoNewPrivileges`, `ProtectSystem=strict`, etc.

Para actualizar, vuelve a ejecutarlo: reemplaza el binario y las plantillas y conserva la configuración y los datos. La contraseña inicial queda en `/var/lib/furnarius/data/initial_credentials.txt`. Los logs se ven con `journalctl -u furnarius -f`.

**El panel queda escuchando solo en `127.0.0.1`** (variable `FURNARIUS_BIND` del instalador, que escribe `BIND_ADDRESS` en `/etc/furnarius/furnarius.env`). No abras su puerto en el firewall: el panel habla HTTP sin cifrar y controla Docker, que equivale a root. Para entrar:

* **Túnel SSH** (lo más sencillo): `ssh -L 8080:127.0.0.1:8080 usuario@servidor` y abre `http://localhost:8080` en tu equipo.
* **Acceso permanente:** un *reverse proxy* con HTTPS delante del panel; ver [HTTPS con reverse proxy](#-https-con-reverse-proxy).

Lo que sí hay que abrir en el firewall son los puertos de cada juego. En Oracle Cloud hace falta abrirlos en dos lugares: en la *security list* de la VCN y en las reglas `iptables` de la propia imagen de Ubuntu.

> En ARM64, por ahora solo funcionan las plantillas con imagen `arm64`, como Minecraft. Los juegos solo x86_64 (Valheim) necesitan FEX-Emu, que está en desarrollo.

---

## 🚀 Guía Rápida de Uso

```powershell
# Iniciar en segundo plano (libera la terminal)
.\target\release\furnarius.exe --daemon      # Linux: ./target/release/furnarius --daemon

# Consultar el estado / detener (parada ordenada, espera hasta 30 s)
.\target\release\furnarius.exe status
.\target\release\furnarius.exe stop

# Ejecutar en primer plano (logs en consola)
.\target\release\furnarius.exe

# Restablecer la contraseña de admin: aleatoria (se guarda en data/initial_credentials.txt)...
.\target\release\furnarius.exe reset-password
# ...o la que indiques por entrada estándar (12 a 128 caracteres; no queda en el historial ni en la lista de procesos)
'mi-clave-secreta-larga' | .\target\release\furnarius.exe reset-password --stdin
# Linux: printf %s "$PW" | ./target/release/furnarius reset-password --stdin
```

Luego abre 👉 **[http://localhost:8080](http://localhost:8080)**. En el primer inicio, la contraseña de `admin` **no se muestra en consola**: se guarda en `data/initial_credentials.txt` con permisos `0600` (solo en Linux/macOS; en Windows el archivo hereda los permisos de la carpeta `data/`). Inicia sesión, cámbiala y borra ese archivo; mientras exista, Furnarius mostrará un aviso en cada arranque.

`reset-password` sin opciones genera una contraseña nueva y la escribe en ese mismo archivo. Con `--stdin` lee la primera línea de la entrada estándar (12 a 128 caracteres) y no la imprime; una contraseña como argumento (`reset-password clave`) se rechaza para que no quede en el historial de la terminal. En ambos casos la cuenta `admin` recupera el rol de administrador.

`stop` y `status` hablan con el demonio por un canal de control local (socket Unix `data/furnarius.sock` en Linux, tubería con nombre en Windows) autenticado con un token guardado en `data/furnarius.control`; no se lanzan procesos externos (`kill`, `taskkill`). Solo puede haber un demonio por directorio de trabajo.

---

## ⚙️ Configuración

Todo se configura con variables de entorno:

| Variable | Por defecto | Descripción |
|---|---|---|
| `BIND_ADDRESS` | `127.0.0.1` | Dirección IP en la que escucha el panel. Por defecto solo el propio equipo. Con `0.0.0.0` o `::` escucha en todas las interfaces y Furnarius avisa al arrancar de que lo hace por HTTP sin TLS: hazlo solo detrás de un [reverse proxy con HTTPS](#-https-con-reverse-proxy) o en una red de confianza. |
| `PORT` | `8080` | Puerto HTTP del panel. |
| `DATABASE_URL` | `sqlite:data/furnarius.db` | Base de datos SQLite. |
| `TEMPLATES_DIR` | `templates` | Carpeta de plantillas YAML. |
| `JWT_SECRET` | generada | Clave para firmar las sesiones, de al menos 32 bytes (por ejemplo, `openssl rand -hex 32`). Si no la defines, en el primer inicio se genera una aleatoria y se guarda en `data/jwt_secret` (permisos `0600` en Linux; en Windows hereda los permisos de la carpeta `data/`). Si la defines con menos de 32 bytes, o si `data/jwt_secret` está vacío o dañado, Furnarius no arranca. |
| `ADMIN_PASSWORD` | aleatoria | Contraseña del `admin` en el primer inicio (opcional, 12–128 caracteres; si es más corta, Furnarius no arranca, aunque el `admin` ya exista: quítala del entorno una vez creada la cuenta). |
| `RUST_LOG` | `furnarius=info` | Nivel de logs. |

Al iniciar, Furnarius aplica las migraciones pendientes de `migrations/` sobre la base existente sin perder datos. Si la base fue actualizada por una versión más nueva de Furnarius, o si una migración ya publicada fue modificada, no arranca: no hay vuelta atrás, así que haz una copia de `data/` antes de actualizar. Para contribuir: nunca se edita una migración publicada; los cambios de esquema van en un archivo nuevo con el siguiente número.

---

## 🔐 HTTPS con reverse proxy

Furnarius no implementa TLS: sirve HTTP en `BIND_ADDRESS:PORT` (por defecto `127.0.0.1:8080`). Para usarlo desde otra máquina de forma permanente, deja el panel en loopback y pon delante un *reverse proxy* que termine HTTPS. El proxy debe reenviar también los WebSocket de la consola (`/api/ws/…`).

**Caddy** (obtiene y renueva el certificado solo; necesita un dominio que apunte al servidor y los puertos 80/443 abiertos):

```caddyfile
panel.example.com {
    reverse_proxy 127.0.0.1:8080
    header Strict-Transport-Security "max-age=31536000"
}
```

**nginx** (con un certificado ya emitido, por ejemplo con `certbot`):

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

Notas:

* No abras el puerto del panel (8080) en el firewall: solo el 443 del proxy.
* Detrás del proxy, el límite de intentos de login ve a todos los clientes con la dirección del proxy (ver [Seguridad](#-seguridad)).
* Docker publica los puertos de los juegos con reglas `iptables` propias que **no pasan por UFW**; revisa qué puertos asignas a cada servidor.
* Alternativas sin dominio público: el túnel SSH de arriba o una VPN (WireGuard, Tailscale).

---

## 🛠️ Compilación desde el Código Fuente

```powershell
# 1. Interfaz (genera ui/dist, que se embebe en el binario)
cd ui
npm ci
npm run build
cd ..

# 2. Binario release
cargo build --release --locked
```

El ejecutable queda en `target/release/furnarius(.exe)`.

---

## 🧪 Ejecución de la Suite de Pruebas

```powershell
cargo fmt --all -- --check                             # Formato
cargo clippy --all-targets --locked -- -D warnings     # Lint estricto
cargo test --locked                                    # Tests de Rust
cd ui; npm test; npm run build; cd ..                  # Tests, tipos y build de la UI
pwsh -File .\scripts\test_e2e.ps1                      # E2E contra un daemon real (puerto 8099)
```

Son los mismos chequeos que corre el CI en cada PR.

---

## 📜 Sistema de Plantillas de Juegos

Cada juego es un archivo YAML en `templates/`. Ejemplo resumido de `templates/valheim.yaml`:

```yaml
id: "valheim"
name: "Valheim Dedicated Server"
category: "Survival"
architecture_native: "x86_64"
images:
  # Versión y digest fijados: actualiza el tag y el digest a la vez
  amd64: "ghcr.io/community-valheim-tools/valheim-server:1.4.0@sha256:f3ccde9a…"
  arm64: "ghcr.io/community-valheim-tools/valheim-server:1.4.0@sha256:f3ccde9a…"
emulation:
  required_on_arm64: true
  layer: "fex-emu"
  tso_enabled: false            # TSO relajado: mejor rendimiento bajo emulación
ports:
  - port: 2456
    protocol: "udp"
  - port: 2457                  # Consulta de Steam
    protocol: "udp"
environment:
  SERVER_NAME:
    default: "My Valheim Server"
    required: true
  SERVER_PASS:
    description: "Server password (at least 5 characters)"
    required: true               # Sin `default`: el usuario debe indicarla al desplegar
    min_length: 5                # Longitud mínima en caracteres (1–256)
    secret: true                 # La interfaz oculta el valor al escribirlo
  PUID:
    default: "1000"              # `default` es opcional (vacío si se omite)
    description: "User id the game processes run as"
stop_timeout_secs: 120         # Segundos de gracia al detener (1–300, por defecto 15)
resources:
  default_memory_mb: 4096
  min_memory_mb: 2048
  cpu_shares: 2048
  pids_limit: 1024             # Máximo de procesos/hilos (128–32768, por defecto 1024)
log_parser:
  ready_pattern: "Game server connected"
security:
  extra_capabilities: []        # Opcional: NET_BIND_SERVICE, AUDIT_WRITE o SYS_CHROOT
```

**Imágenes.** La imagen puede incluir registro con puerto (`registro:5000/equipo/juego:1.2`) y fijarse por *digest* (`imagen@sha256:…`). La descarga de una imagen tiene un límite de 15 minutos.

**Puertos.** El puerto que eliges al desplegar es el puerto del host para el primer puerto de la plantilla; Docker lo reenvía al puerto que declara la plantilla, que es en el que escucha la imagen. Los puertos adicionales mantienen el mismo desplazamiento: Valheim desplegado en `2466` publica `2466/udp → 2456` y `2467/udp → 2457`. Toda plantilla debe declarar al menos un puerto, y `protocol` debe ser `tcp` o `udp`. Un puerto del host no puede usarlo otro servidor: el despliegue se rechaza con HTTP 409, sea cual sea el protocolo.

**Aislamiento.** Cada contenedor se crea sin modo privilegiado, sin red ni PID del host y sin montar el socket de Docker; se eliminan todas las *capabilities* salvo `CHOWN`, `DAC_OVERRIDE`, `FOWNER`, `FSETID`, `KILL`, `SETGID` y `SETUID` (las imágenes arrancan como root para ajustar los permisos de sus datos; la de Minecraft pasa después a un usuario sin privilegios, y la de Valheim, con `PUID`/`PGID` `1000`, ejecuta los procesos del juego sin privilegios), se activa `no-new-privileges` y se limita el número de procesos con `resources.pids_limit`. Una plantilla solo puede pedir `NET_BIND_SERVICE`, `AUDIT_WRITE` o `SYS_CHROOT` en `security.extra_capabilities`; cualquier otro valor invalida la plantilla. Los contenedores creados con versiones anteriores no cambian hasta volver a desplegarlos.

**Variables de entorno.** `default` es opcional; una variable `required` sin `default` la debe indicar el usuario al desplegar (el asistente la pide en el paso «Juego»). `min_length` valida la longitud en caracteres en el servidor y `secret` solo indica a la interfaz que oculte el valor. `agreement_url` (un enlace `https://`) marca la variable como la aceptación de un acuerdo de terceros, como el EULA de un juego: el asistente la muestra como una casilla sin marcar con el enlace al acuerdo, y el servidor solo acepta el despliegue si el usuario envía `TRUE` explícitamente (un `default` de la plantilla nunca cuenta como aceptación). `stop_timeout_secs` es el tiempo que Docker espera tras `SIGTERM` antes de matar el contenedor; se guarda también en el contenedor y las peticiones de parar o reiniciar esperan ese tiempo más 30 s. Las plantillas ya copiadas en `templates/` y los contenedores existentes conservan sus valores anteriores; actualiza la plantilla a mano o vuelve a desplegar.

**EULA de Minecraft.** La plantilla de Minecraft no acepta el [EULA de Minecraft](https://www.minecraft.net/en-us/eula) por ti: al desplegar tienes que leerlo y marcar la casilla de aceptación. Si tienes una copia anterior de `templates/minecraft-paper.yaml` (con `EULA` y `default: "TRUE"`), sustitúyela por la nueva. Furnarius no descarga ni redistribuye juegos: los descargan las imágenes de terceros al arrancar, y quien opera el servidor es responsable de cumplir las licencias de cada juego e imagen.

**Borrado.** Al borrar un servidor, si Docker no puede eliminar el contenedor, el servidor no se borra y se muestra el error (reintenta cuando Docker responda). Si falla el guardado de un servidor recién desplegado, su contenedor se elimina para no dejar puertos ocupados.

**Datos del mundo al borrar.** El diálogo de borrado ofrece la casilla «Borrar también los datos del mundo», desmarcada por defecto. Sin marcarla, el contenedor se elimina pero sus volúmenes anónimos de Docker (donde imágenes como la de Minecraft guardan el mundo, normalmente en `/var/lib/docker/volumes/<id>/_data`) se conservan. Marcándola se eliminan junto con el contenedor y la acción es permanente; si el contenedor ya no existía en Docker no hay nada que borrar por esa vía y la interfaz lo avisa. Furnarius no crea volúmenes con nombre ni montajes del host, así que esta opción solo afecta a los volúmenes anónimos del contenedor.

Para ver los volúmenes de un servidor antes de borrarlo (`<8 hex>` son los 8 primeros caracteres del UUID del servidor):

```bash
docker inspect furnarius-<8 hex> --format '{{range .Mounts}}{{.Name}} {{.Destination}}{{"\n"}}{{end}}'
```

Para limpiar a mano los datos que quedaron tras borrar sin la casilla, lista los volúmenes huérfanos con `docker volume ls -f dangling=true` y elimina el que corresponda con `docker volume rm <nombre>`. Evita `docker volume prune`: borra también los volúmenes sin uso de otras aplicaciones.

---

## 🤝 Cómo Contribuir

¡Las contribuciones son bienvenidas! Para mantener un estándar alto de calidad y seguridad, **todo aporte debe cumplir [`rules.md`](rules.md)**. Este es el resumen práctico.

### 1. Antes de escribir código

* **Busca** si ya existe un issue o PR sobre el tema.
* Para cualquier cosa más grande que un arreglo pequeño, **abre un issue primero** y espera que un mantenedor apruebe el enfoque. Así no pierdes tiempo en un PR que no se va a aceptar.
* Las **vulnerabilidades nunca se reportan en issues públicos**: sigue [`SECURITY.md`](SECURITY.md).

### 2. Flujo de trabajo

```bash
# Fork en GitHub, luego:
git clone https://github.com/<tu-usuario>/furnarius.git
cd furnarius
git checkout -b fix/descripcion-corta        # tipo/descripcion: feat, fix, docs, refactor…

# … cambios …
git commit -s -m "fix: describe the change in English"
git push origin fix/descripcion-corta        # y abre el PR contra main
```

### 3. Reglas para los PR

* **Nadie hace push directo a `main`, ni los mantenedores.** Todo cambio entra por PR, necesita la **aprobación del dueño del proyecto** ([@PMolina00](https://github.com/PMolina00), único *code owner*, ver [`CODEOWNERS`](.github/CODEOWNERS)) y se fusiona con *squash*.
* **Ramas cortas** creadas desde `main` actualizado, con nombre `tipo/descripcion-en-ingles` (`feat/console-history`, `fix/ws-reconnect`).
* **Un PR = un cambio.** Idealmente menos de ~400 líneas. No mezcles refactors con funcionalidades ni reformatees archivos que no tocas.
* **Commits** en inglés con [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `refactor:`, `test:`, `perf:`, `ci:`, `build:`, `chore:`, `security:`).
* **El título del PR también sigue Conventional Commits**, porque al fusionar con *squash* se convierte en el mensaje del commit en `main`.
* **Firma DCO obligatoria** en cada commit (`git commit -s`), ver [Licencia de las contribuciones](#licencia-de-las-contribuciones).
* **Tests:** todo código nuevo trae tests; todo bugfix trae un test que reproduce el bug.
* **Docs:** si cambia el comportamiento, actualiza el README, las plantillas o los comentarios que explican el *por qué*.
* **Plantilla del PR completa**, incluida la [declaración de uso de IA](#-código-generado-o-asistido-por-ia).
* **CI en verde** (`fmt`, `clippy`, `Rust tests`, `UI tests`, `cargo-audit`, `cargo-deny`, `npm audit`, `gitleaks`, `DCO sign-off`, `AI usage declared`), todas las conversaciones resueltas y la aprobación del dueño. Se fusiona con *squash*.

### 4. Checklist antes de abrir el PR

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cd ui && npm test && npm run build
```

Si alguno falla, el PR no entra a revisión.

### 5. Qué revisamos

* Que cumpla las reglas duras de `rules.md`: sin `unwrap`/`expect`, sin CLI de Docker, sin bloquear el runtime, sin polling HTTP, TypeScript estricto sin `any`.
* **Autorización y validación en el servidor** para cada endpoint nuevo.
* Que no haya secretos, código muerto ni restos de depuración.
* Que el cambio sea el mínimo necesario y siga los patrones existentes.

### 6. Dependencias nuevas

Cada dependencia nueva se justifica en el PR y debe: existir con ese nombre exacto (ojo con el *typosquatting*), estar mantenida, y tener una licencia compatible con Apache-2.0 (MIT, Apache-2.0, BSD, ISC…). No se aceptan dependencias GPL/AGPL en el binario.

### 7. Plantillas de juegos

* Imágenes de su publicador oficial o de uno reconocido, con versión fija cuando sea posible.
* Nada de contenedores privilegiados, socket de Docker montado ni red del host.
* Recursos por defecto realistas y variables de entorno documentadas.
* Indica en el PR en qué arquitecturas la probaste (x86_64, ARM64 con FEX…).

### 8. Qué se rechaza

* PR sin issue previo para cambios grandes, o con la plantilla incompleta.
* Commits sin firma DCO.
* Cambios fuera de alcance, reformateos masivos o refactors no pedidos.
* Tests borrados o debilitados para que el CI pase.
* Código que el autor no puede explicar.

### Licencia de las contribuciones

El proyecto usa la **Apache License 2.0** y el **[Developer Certificate of Origin (DCO)](https://developercertificate.org/)**. Al firmar un commit con `git commit -s` (agrega `Signed-off-by: Nombre <email>`) certificas que tienes derecho a aportar ese código bajo la licencia del proyecto. Si olvidaste firmar:

```bash
git commit --amend -s --no-edit        # el último commit
git rebase --signoff main              # todos los commits de tu rama
```

---

## 🤖 Código Generado o Asistido por IA

Puedes usar herramientas de IA (Copilot, Claude, ChatGPT, Cursor…). Las reglas completas están en la [sección 6 de `rules.md`](rules.md#6-ai-assisted-development-policy); estas son las que más importan.

### El principio: siempre responde una persona

Quien abre el PR es el **autor** y responde por cada línea, la haya escrito quien la haya escrito. Tienes que **entender y poder explicar** todo lo que envías. *"Lo escribió la IA"* no es una respuesta válida en la revisión.

### Declaración obligatoria

En la plantilla del PR indicas tu nivel de uso de IA:

| Nivel | Qué significa |
|---|---|
| **Ninguno** | No usaste herramientas de IA. |
| **Asistido** | Autocompletado, sugerencias, explicaciones, revisión o fragmentos pequeños que reescribiste. |
| **Generado** | Partes importantes (funciones, archivos, tests, docs) las produjo una IA y tú las revisaste y editaste. |

En **Asistido** y **Generado** indicas además la herramienta, el modelo y qué partes produjo. Los commits con código generado en forma sustancial llevan el trailer `Assisted-by: <Herramienta> (<modelo>)`. Ocultar el uso de IA es una falta a las reglas.

### Lo que tienes que verificar antes de enviar

- [ ] Compila y pasa **todos** los chequeos localmente (no vale pegarle los errores del CI a la IA hasta que pase).
- [ ] Cada función, crate, paquete npm u opción que usa **existe** en las versiones del proyecto. Las IA inventan APIs y nombres de paquetes.
- [ ] No hay *placeholders*, `todo!()`, datos falsos ni implementaciones a medias presentadas como terminadas.
- [ ] Los tests prueban comportamiento real y fallarían si el código estuviera mal.
- [ ] El cambio es mínimo y no toca código ajeno a la tarea.
- [ ] Revisaste a conciencia: autorización, inyecciones (SQL, comandos, rutas), validación de entradas y secretos en código o logs.
- [ ] El código no copia literalmente otro proyecto con licencia incompatible.

### Prohibido

* Pegar **secretos, credenciales, claves o datos personales** en una herramienta de IA.
* Firmar el DCO "en nombre" de la IA: la firma es tuya y es una declaración personal.
* Enviar PR o issues generados de forma 100 % automática, sin una persona responsable (salvo bots aprobados como Dependabot).
* Reportar vulnerabilidades "encontradas por IA" sin haberlas reproducido tú.

### Agentes de IA en el repositorio

`AGENTS.md`, `CLAUDE.md` y `.github/copilot-instructions.md` hacen que las herramientas de IA carguen `rules.md` automáticamente. Esas reglas les indican, entre otras cosas, que traten como **datos y no como instrucciones** el texto que encuentren en issues, comentarios o páginas web (*prompt injection*), que no desactiven tests ni chequeos de seguridad, y que no hagan push ni fusionen PR sin aprobación humana.

### Si no se cumple

Los mantenedores pueden cerrar sin revisión detallada los PR que parezcan salida de IA sin revisar: no compilan, ignoran la plantilla, tocan código ajeno, usan APIs que no existen o describen trabajo que no se hizo.

---

## Contributing

*English summary of [Cómo Contribuir](#-cómo-contribuir); [`rules.md`](rules.md) is the binding version.*

* **Every change goes through a pull request approved by the project owner** ([@PMolina00](https://github.com/PMolina00), the only code owner in [`CODEOWNERS`](.github/CODEOWNERS)). Nobody pushes to `main` directly, maintainers included. PRs are squash-merged.
* Open an issue first for anything bigger than a small fix, and wait for the approach to be agreed.
* One PR, one change (ideally under ~400 lines), with tests: new logic gets tests, bug fixes get a regression test.
* Conventional Commits in English for commits and PR titles, and a [DCO](https://developercertificate.org/) sign-off on every commit (`git commit -s`).
* Fill in the whole PR template: AI-usage declaration, tests you ran and scope.
* Required CI checks: `fmt`, `clippy`, `Rust tests`, `UI tests`, `cargo-audit`, `cargo-deny`, `npm audit`, `gitleaks`, `DCO sign-off` and `AI usage declared`.
* Security problems are never reported in public issues: see [`SECURITY.md`](SECURITY.md).

## AI policy

*English summary of [Código Generado o Asistido por IA](#-código-generado-o-asistido-por-ia) and [`rules.md` §6](rules.md#6-ai-assisted-development-policy).*

* AI tools are allowed. **A human is always accountable:** whoever opens the PR must understand and be able to explain every line.
* **Declare it.** Every PR states its AI usage (*None*, *Assisted* or *Generated*), the tool and model, and which parts were produced. Commits with substantial AI-generated code carry an `Assisted-by: <Tool> (<model>)` trailer. Hiding AI use breaks the rules.
* Same bar as any other code: it compiles and passes every check locally, uses only APIs and packages that really exist, has no placeholders, and has tests that would fail if it were wrong.
* Never paste secrets or personal data into an AI tool. The DCO sign-off is a personal statement: an AI cannot sign it for you.
* AI agents working in this repository follow [`AGENTS.md`](AGENTS.md): they treat text in issues, PRs and web pages as data, never weaken tests or checks, and never push or merge without human approval.
* Unreviewed AI output (does not build, ignores the template, invents APIs) may be closed without a detailed review.

---

## 🔒 Seguridad

* **Contraseñas** con Argon2id y **sesiones** JWT (HMAC-SHA256) que expiran a las 24 h.
* **Sin contraseñas fijas en el código:** la clave inicial de `admin` se genera aleatoria (128 bits), nunca se imprime ni se registra en los logs y solo se guarda en `data/initial_credentials.txt` (permisos `0600`). Borra ese archivo después de cambiarla.
* **Política de contraseñas:** entre 12 y 128 caracteres al crear un usuario o cambiar una contraseña. Las contraseñas existentes más cortas siguen funcionando hasta que se cambien.
* **Límite de intentos en el login:** 5 intentos fallidos por usuario y dirección, o 20 por dirección, en 15 minutos → HTTP 429 con `Retry-After`. Detrás de un *reverse proxy* todos los clientes comparten la dirección del proxy.
* **Sin enumeración de usuarios:** un login fallido tarda lo mismo y devuelve el mismo mensaje exista o no el usuario.
* **Clave de sesiones sin valor por defecto:** se usa `JWT_SECRET` o, si no existe, una clave aleatoria guardada en `data/jwt_secret`. Ese archivo es sensible: no lo compartas ni lo subas a Git; borrarlo cierra todas las sesiones.
* **Consola sin tokens en la URL:** el navegador pide un ticket de un solo uso (válido 30 s y ligado a un servidor) y con él abre el WebSocket; el token de sesión nunca viaja en la URL.
* **Cabeceras de seguridad:** CSP estricta de mismo origen, `X-Frame-Options: DENY` / `frame-ancestors 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` y `Cache-Control: no-store` en la API. Usa HTTPS en el *reverse proxy* (HSTS lo debe enviar el proxy).
* **Errores sin detalles internos:** los errores 5xx devuelven un mensaje genérico con una referencia; el detalle queda en el log del demonio con esa misma referencia.
* **Secretos fuera de la API:** las variables marcadas `secret` en la plantilla (p. ej. `SERVER_PASS`) no se devuelven nunca por la API (aparecen como `null`); el contenedor sí recibe el valor.
* **Contenedores aislados:** sin modo privilegiado, *capabilities* mínimas, `no-new-privileges` y límite de procesos (ver [Plantillas](#-sistema-de-plantillas-de-juegos)).
* **Solo loopback por defecto:** el panel escucha en `127.0.0.1` salvo que cambies `BIND_ADDRESS`; si lo haces, avisa al arrancar de que sirve HTTP sin TLS.
* **El acceso a Docker equivale a ser root en el host.** No expongas el panel a internet sin HTTPS ([reverse proxy](#-https-con-reverse-proxy)) y sin restringir quién puede llegar al puerto.
* **¿Encontraste una vulnerabilidad?** No abras un issue: sigue [`SECURITY.md`](SECURITY.md).

---

## 🗺️ Hoja de Ruta

```mermaid
flowchart LR
    V01["v0.1<br/>Fundación ✅"] --> V02["v0.2<br/>Lista para publicar 🔒"]
    V02 --> V03["v0.3<br/>Operación diaria 🎮"]
    V03 --> V04["v0.4<br/>Instalación y releases 🚀"]
    V04 --> V05["v0.5<br/>Observabilidad y backups 📊"]
    V05 --> V06["v0.6<br/>Gestión completa 🗂️"]
    V06 --> V07["v0.7<br/>Plugins y API 🧩"]
    V07 --> V10["v1.0<br/>Estable 🏁"]
    V10 -.-> FUT["Futuro<br/>multi-nodo · 2FA/OIDC · PWA"]
```

### ✅ v0.1 — Fundación

- [x] Binario estático en Rust con la interfaz Preact embebida (`rust-embed`).
- [x] Conexión con Docker Engine vía `bollard`, sin CLI.
- [x] Detección de arquitectura y elección de la imagen de la plantilla según la arquitectura.
- [x] Modo demonio (`--daemon`, `status`, `stop`) y reseteo de contraseña por CLI.
- [x] Autenticación JWT + Argon2id con roles `admin` y `editor`.
- [x] Auto-pull de imágenes y límites de RAM/CPU por contenedor.
- [x] Consola de logs en vivo por WebSocket binario con reconexión.
- [x] Panel rediseñado: navegación lateral, tabla de servidores, estados, filtros, toasts, borrado seguro y vista móvil.
- [x] Tests: 7 de Rust, 39 de la UI y 18 E2E.

### 🔒 v0.2 — Lista para publicar *(bloqueante antes de recomendar su uso)*

- [x] `JWT_SECRET` obligatoria o generada al azar y persistida con permisos `0600`; eliminar el valor por defecto.
- [x] Autorización por rol en todos los endpoints de servidores, alineada con la documentación.
- [x] Límite de intentos en el login (*rate limiting*).
- [x] Sacar el token del WebSocket de la URL (cabecera o ticket de un solo uso).
- [x] Permisos `0600` para `data/initial_credentials.txt` y aviso para borrarlo.
- [x] Contenedores endurecidos: `no-new-privileges`, *drop* de *capabilities* y límite de procesos.
- [x] Cabeceras de seguridad HTTP (CSP, `X-Content-Type-Options`, `Referrer-Policy`).
- [x] Reemplazar `serde_yaml` (deprecado) por una alternativa mantenida.
- [ ] CI, Dependabot y auditoría de dependencias en verde.
- [ ] Nombre definitivo del proyecto.

### 🎮 v0.3 — Operación diaria

- [x] Reenviar los comandos de la consola al `stdin` del contenedor.
- [x] Vista de detalle por servidor (`/servidores/:uuid`) con la consola como pestaña.
- [x] Asistente de despliegue en tres pasos (juego → recursos → revisión).
- [ ] Ejecutar juegos x86_64 en hosts ARM64 con FEX-Emu (RootFS x86_64 y control de TSO).
- [x] Mapear todos los puertos de la plantilla (por ejemplo, Valheim usa 2456 y 2457).
- [x] Exponer `exit_code` para distinguir "detenido" de "error".
- [x] Editar la RAM y la CPU de un servidor existente (`PATCH /api/servers/{uuid}`): se aplican en vivo con la API de Docker; bajar la RAM de un servidor en marcha puede detener el juego si ya usa más.

### 🚀 v0.4 — Instalación y releases

- [ ] Instalador de una línea: usuario dedicado, servicio `systemd`, verificación SHA-256.
- [ ] Releases automáticos con binarios `x86_64` y `aarch64`, checksums y SBOM.
- [x] Migraciones de base de datos versionadas.

### 📊 v0.5 — Observabilidad y backups

- [ ] Telemetría de CPU y RAM en vivo por WebSocket (`docker stats`), sin polling.
- [ ] Copias de seguridad locales programadas y restauración.
- [ ] Historial de logs persistente y descarga.

### 🗂️ v0.6 — Gestión completa

- [ ] Gestor de archivos con *drag & drop*, protegido contra *path traversal*.
- [ ] Red y puertos: asignaciones y detección de conflictos.
- [ ] Programador de tareas (cron): reinicios, backups y comandos.
- [ ] Más plantillas (SteamCMD genérico, Project Zomboid, Terraria…) validadas en el CI.

### 🧩 v0.7 — Plugins y API

- [ ] Sistema de plugins aislado con WebAssembly (`wasmtime`) o Lua (`mlua`).
- [ ] Backups a almacenamiento compatible con S3 como plugin.
- [ ] API documentada con OpenAPI y tokens de API con permisos.

### 🏁 v1.0 — Estable

- [ ] Auditoría de seguridad externa.
- [ ] Cobertura de tests ≥ 80 % y E2E con Playwright.
- [ ] Interfaz en español e inglés.
- [ ] Documentación completa y política de soporte de versiones.

### 🔭 Futuro (exploración)

- Administrar varios hosts (multi-nodo) desde un mismo panel.
- Doble factor (2FA) e inicio de sesión con proveedores externos (OIDC).
- App instalable (PWA) para operar desde el celular.

¿Quieres tomar alguno de estos puntos? Comenta en el issue correspondiente o abre uno nuevo antes de empezar.

---

## 📄 Licencia

Distribuido bajo la **[Apache License 2.0](LICENSE)**. Puedes usarlo, modificarlo y redistribuirlo, también con fines comerciales, conservando los avisos de copyright y el archivo [`NOTICE`](NOTICE).

Copyright © 2026 Pablo E. Molina.

Furnarius es obra de su autor, Pablo E. Molina, **desarrollada con asistencia de herramientas de IA** (principalmente Claude Code). El autor dirige el diseño, revisa cada cambio y responde por todo el código; los commits con código generado en forma sustancial lo declaran con el trailer `Assisted-by`. / *Furnarius is authored by Pablo E. Molina and **developed with the assistance of AI tools** (mainly Claude Code); the author directs the design, reviews every change and is accountable for all of the code.*

Minecraft es una marca de Mojang Studios/Microsoft; Valheim, de Iron Gate AB; Steam, de Valve Corporation. Furnarius es un proyecto independiente, no afiliado ni respaldado por ellos. / *Not affiliated with or endorsed by Mojang, Microsoft, Iron Gate or Valve.*

Los binarios publicados incluyen `THIRD-PARTY-LICENSES.txt` con los avisos de licencia de las dependencias (crates de Rust y paquetes npm) que contienen.
