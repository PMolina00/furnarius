# 🐦 Furnarius

[English](README.md) | **Español**

> **Gestor y panel de control de servidores de juegos, ultraligero y multiarquitectura**, compilado como un único binario estático de Rust con una interfaz web Preact embebida.

[![CI](https://github.com/PMolina00/furnarius/actions/workflows/ci.yml/badge.svg)](https://github.com/PMolina00/furnarius/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/License-Apache%202.0-blue.svg)](LICENSE)
[![Rust Version](https://img.shields.io/badge/Rust-1.88%2B-orange.svg?logo=rust)](https://www.rust-lang.org/)
[![Preact](https://img.shields.io/badge/Frontend-Preact%20%2B%20Vite%20%2B%20TS-673ab7.svg?logo=preact)](https://preactjs.com/)
[![Docker API](https://img.shields.io/badge/Docker-Bollard%20(Zero%20CLI)-2496ed.svg?logo=docker)](https://github.com/fussybeaver/bollard)
[![Architecture](https://img.shields.io/badge/Arch-x86__64%20%7C%20AArch64-blue.svg)](#instalación)

> [!WARNING]
> **Proyecto en fase temprana (pre-1.0).** Todavía no está listo para exponerse a internet. Lee [Seguridad](#seguridad) y [Estado del proyecto](#estado-del-proyecto) antes de usarlo en un servidor real.

## Contenido

- [Qué es](#qué-es)
- [Capturas](#capturas)
- [Instalación](#instalación)
- [Uso](#uso)
- [Estado del proyecto](#estado-del-proyecto)
- [Contribuir](#contribuir) · [Política de IA](#política-de-ia)
- [Seguridad](#seguridad)
- [Licencia](#licencia)

Documentación adicional (en inglés): [configuración y HTTPS](docs/configuration.md) · [plantillas de juegos](docs/templates.md) · [desarrollo](docs/development.md).

---

## Qué es

**Furnarius** es un panel autoalojado para desplegar y ejecutar servidores de juegos en contenedores Docker, una alternativa ligera a Pterodactyl, PufferPanel o AMP. Se construye sobre cuatro ideas:

1. **Huella mínima:** huella de memoria pequeña (unos **30 MB de RSS** en reposo, medidos en una compilación glibc) y un único binario autocontenido.
2. **Sin dependencias en ejecución:** la interfaz web (Preact + TypeScript + Vite) va embebida en el ejecutable con `rust-embed`. Sin Node.js, Nginx ni servidor web externo.
3. **Docker solo a través de su API:** cada operación con contenedores e imágenes pasa por la API del Docker Engine mediante `bollard`. El daemon nunca ejecuta `docker` ni una shell.
4. **Multiarquitectura:** detecta la CPU (`x86_64` o `aarch64`) y elige la imagen de la plantilla para ella. Para juegos solo x86 en hosts ARM inyectará una capa de emulación (FEX-Emu) con control del modelo de memoria TSO; *en desarrollo:* la inyección de FEX-Emu aún no está implementada.

Funciones principales:

* 🚀 **Binario estático único** con **modo daemon** (`--daemon`, `status`, `stop`).
* 🔑 **Autenticación:** contraseñas Argon2id y sesiones JWT que caducan a las 24 h. Toda ruta de la API exige sesión salvo `/api/health` y `/api/auth/login`.
* 👥 **Roles:** `admin` (todo, incluidos los usuarios) y `editor` (desplegar, arrancar, parar, reiniciar, consola; no puede borrar servidores, recargar plantillas ni gestionar usuarios). El rol se lee de la base de datos en cada petición, así que borrar o degradar a un usuario surte efecto al instante.
* 📦 **Plantillas independientes del juego:** cada juego es un fichero YAML en `templates/` (Minecraft Paper y Valheim incluidos); ver [docs/templates.md](docs/templates.md).
* 📊 **Límites duros de recursos** en cada contenedor (memoria, CPU shares, número de procesos) y contenedores endurecidos (sin modo privilegiado, capacidades mínimas, `no-new-privileges`).
* ⚡ **Consola en vivo por WebSocket** con streaming binario, latidos y reconexión automática; los comandos que escribes van al stdin del juego.
* 🔄 **Estado sincronizado con Docker en tiempo real** mediante su flujo de eventos (sin polling): caídas, reinicios y cambios hechos fuera de Furnarius aparecen en el panel, con el código de salida.
* 🖥️ **Panel web:** tema oscuro, navegación lateral, estados claros, filtros, asistente de despliegue y diseño móvil. La interfaz está en **inglés** por defecto y también en **español**: sigue el idioma del navegador y se cambia desde la pantalla de acceso, la barra lateral o la página de la cuenta.

> **¿Por qué «Furnarius»?** *Furnarius* es el género del hornero, un ave sudamericana muy querida en Argentina que construye sólidos nidos de barro con forma de horno. Eso es lo que este proyecto aspira a ser: ligero, robusto y un buen hogar para cada servidor.
>
> **Nombre anterior:** hasta diciembre de 2026 el proyecto se llamó **Hornero**. Se renombró antes de su publicación para evitar confusiones con otros proyectos que usan ese nombre; el binario, las rutas (`/etc/furnarius`, `/var/lib/furnarius`), el servicio systemd y las variables `FURNARIUS_*` cambiaron en consecuencia.

---

## Capturas

Generadas desde la interfaz real con datos de demostración inventados por [`scripts/screenshots/run.sh`](scripts/screenshots/README.md).

| Servidores | Detalle del servidor |
|---|---|
| ![Lista de servidores con cuatro servidores de demostración](docs/screenshots/servers.png) | ![Página de detalle de un servidor Valheim de demostración](docs/screenshots/server-detail.png) |
| **Asistente de despliegue** | **Plantillas** |
| ![Asistente de despliegue, paso del juego](docs/screenshots/deploy-wizard.png) | ![Catálogo de plantillas](docs/screenshots/templates.png) |

---

## Instalación

En Ubuntu o Debian con systemd, en `x86_64` o `aarch64`:

1. **Ejecuta el instalador** (como root):

   ```bash
   curl -fsSL https://github.com/PMolina00/furnarius/releases/latest/download/install.sh | sudo sh
   ```

   Para una versión concreta o una pre-release: `curl -fsSL https://github.com/PMolina00/furnarius/releases/download/<tag>/install.sh | sudo FURNARIUS_VERSION=<tag> sh`.

2. **Abre un túnel SSH** desde tu ordenador (el panel solo escucha en `127.0.0.1`):

   ```bash
   ssh -L 8080:127.0.0.1:8080 usuario@tu-servidor
   ```

3. **Inicia sesión** en <http://localhost:8080> como `admin` con la contraseña guardada en `/var/lib/furnarius/data/initial_credentials.txt`. Cámbiala desde el menú de la cuenta y borra ese fichero.

El instalador instala Docker Engine desde el repositorio apt oficial de Docker si falta; crea el usuario de sistema `furnarius` y lo añade al grupo `docker` (**ese grupo equivale a root en el host**); descarga el binario estático para tu arquitectura y verifica su SHA-256 contra `SHA256SUMS`; copia las plantillas a `/usr/share/furnarius/templates`; escribe la configuración en `/etc/furnarius/furnarius.env` (modo `0640`) con los datos en `/var/lib/furnarius`; e instala y arranca el servicio systemd `furnarius`, endurecido (`NoNewPrivileges`, `ProtectSystem=strict`, …).

Vuelve a ejecutarlo para actualizar: reemplaza el binario y las plantillas y conserva la configuración y los datos. Logs: `journalctl -u furnarius -f`.

No abras el puerto del panel en el cortafuegos: habla HTTP sin cifrar y controla Docker. Para acceso remoto permanente pon delante un proxy inverso con HTTPS ([docs/configuration.md](docs/configuration.md#https-with-a-reverse-proxy)). Solo hace falta abrir los puertos de cada juego.

> En ARM64 solo funcionan hoy las plantillas con imagen `arm64` (como Minecraft). Los juegos solo x86_64 (Valheim) necesitan FEX-Emu, que está en desarrollo.

Furnarius no se distribuye como imagen de contenedor: es un daemon que controla el Docker Engine del host, así que se ejecuta directamente en el host (el instalador lo configura como servicio systemd).

Para compilar desde el código fuente, consulta [docs/development.md](docs/development.md).

---

## Uso

El binario se gestiona a sí mismo con una CLI pequeña (`furnarius --help` la lista). Con el instalador, systemd lo ejecuta por ti; desde una compilación local:

```bash
./target/release/furnarius --daemon     # arrancar en segundo plano (libera la terminal)
./target/release/furnarius status       # ¿está en marcha?
./target/release/furnarius stop         # parada ordenada (espera hasta 30 s)
./target/release/furnarius              # ejecutar en primer plano con logs en la consola
./target/release/furnarius --version    # mostrar la versión

# Restablecer la contraseña de admin: aleatoria (se escribe en data/initial_credentials.txt)...
./target/release/furnarius reset-password
# ...o una que proporcionas por la entrada estándar (de 12 a 128 caracteres; nunca en el historial de la shell ni en la lista de procesos)
printf %s "$NEW_PASSWORD" | ./target/release/furnarius reset-password --stdin
```

En Windows usa `.\target\release\furnarius.exe` y, para `--stdin`, `'tu-contraseña-larga' | .\target\release\furnarius.exe reset-password --stdin`.

Después abre <http://localhost:8080>. En el primer arranque la contraseña de `admin` **no se imprime**: se escribe en `data/initial_credentials.txt` con modo `0600` (Linux/macOS; en Windows el fichero hereda los permisos de `data/`). Inicia sesión, cámbiala y borra el fichero; mientras exista, Furnarius avisa en cada arranque. Una contraseña pasada como argumento (`reset-password secreto`) se rechaza para que nunca quede en el historial de la shell. En ambos casos la cuenta `admin` recupera el rol de administrador.

En el panel, **New server** abre un asistente de tres pasos (juego → recursos → revisión). Cada servidor tiene una página de detalle con su consola en vivo, sus recursos (la memoria y la CPU se pueden cambiar con el servidor en marcha) y las acciones de arrancar, parar, reiniciar y borrar.

Todo se configura con variables de entorno (`BIND_ADDRESS`, `PORT`, `DATABASE_URL`, `TEMPLATES_DIR`, `JWT_SECRET`, `ADMIN_PASSWORD`, `RUST_LOG`); ver [docs/configuration.md](docs/configuration.md).

---

## Estado del proyecto

Furnarius está en **pre-1.0** y aún no se recomienda para servidores expuestos a internet. Lo que funciona hoy: desplegar, ejecutar y borrar contenedores desde plantillas, consola en vivo, roles, límite de intentos de acceso, contenedores endurecidos, migraciones de base de datos, el instalador de una línea y binarios estáticos de release para `x86_64` y `aarch64`.

```mermaid
flowchart LR
    V01["v0.1<br/>Base ✅"] --> V02["v0.2<br/>Listo para publicar 🔒"]
    V02 --> V03["v0.3<br/>Operación diaria 🎮"]
    V03 --> V04["v0.4<br/>Instalación y releases 🚀"]
    V04 --> V05["v0.5<br/>Observabilidad y copias 📊"]
    V05 --> V06["v0.6<br/>Gestión completa 🗂️"]
    V06 --> V07["v0.7<br/>Plugins y API 🧩"]
    V07 --> V10["v1.0<br/>Estable 🏁"]
    V10 -.-> FUT["Futuro<br/>multinodo · 2FA/OIDC · PWA"]
```

### ✅ v0.1 — Base

- [x] Binario estático de Rust con la interfaz Preact embebida (`rust-embed`).
- [x] Docker Engine mediante `bollard`, sin la CLI.
- [x] Detección de arquitectura e imágenes de plantilla por arquitectura.
- [x] Modo daemon (`--daemon`, `status`, `stop`) y restablecimiento de contraseña por CLI.
- [x] Autenticación JWT + Argon2id con roles `admin` y `editor`.
- [x] Descarga automática de imágenes y límites de RAM/CPU por contenedor.
- [x] Consola de logs en vivo por WebSocket binario con reconexión.
- [x] Panel con navegación lateral, tabla de servidores, estados, filtros, avisos, borrado seguro y diseño móvil.

### 🔒 v0.2 — Listo para publicar *(bloqueante antes de recomendarlo)*

- [x] `JWT_SECRET` obligatorio o generado al azar y guardado con `0600`; sin valor por defecto.
- [x] Autorización por rol en cada endpoint de servidores.
- [x] Límite de intentos de acceso.
- [x] Sin token de sesión en la URL del WebSocket (ticket de un solo uso).
- [x] Permisos `0600` para `data/initial_credentials.txt` y aviso para borrarlo.
- [x] Contenedores endurecidos: `no-new-privileges`, capacidades eliminadas y límite de procesos.
- [x] Cabeceras de seguridad HTTP (CSP, `X-Content-Type-Options`, `Referrer-Policy`).
- [x] Sustituir el `serde_yaml` obsoleto por una alternativa mantenida.
- [x] Nombre definitivo del proyecto.
- [ ] CI, Dependabot y auditorías de dependencias en verde.

### 🎮 v0.3 — Operación diaria

- [x] Reenviar los comandos de la consola al `stdin` del contenedor.
- [x] Página de detalle por servidor con la consola como pestaña.
- [x] Asistente de despliegue de tres pasos (juego → recursos → revisión).
- [ ] Ejecutar juegos x86_64 en hosts ARM64 con FEX-Emu (RootFS x86_64 y control de TSO).
- [x] Publicar todos los puertos de la plantilla (Valheim usa 2456 y 2457).
- [x] Exponer `exit_code` para distinguir «parado» de «error».
- [x] Editar la RAM y la CPU de un servidor existente, aplicado en vivo mediante la API de Docker.

### 🚀 v0.4 — Instalación y releases

- [x] Instalador de una línea: usuario dedicado, servicio `systemd`, verificación SHA-256.
- [ ] Releases automatizadas con binarios `x86_64` y `aarch64`, sumas de verificación y SBOM.
- [x] Migraciones de base de datos versionadas.

### 📊 v0.5 — Observabilidad y copias de seguridad

- [ ] Telemetría de CPU y RAM en vivo por WebSocket (`docker stats`), sin polling.
- [ ] Copias de seguridad locales programadas y restauración.
- [ ] Historial de logs persistente y descarga.

### 🗂️ v0.6 — Gestión completa

- [ ] Gestor de ficheros con arrastrar y soltar, protegido contra path traversal.
- [ ] Red y puertos: asignaciones y detección de conflictos.
- [ ] Planificador de tareas (cron): reinicios, copias y comandos.
- [ ] Más plantillas (SteamCMD genérico, Project Zomboid, Terraria…) validadas en CI.

### 🧩 v0.7 — Plugins y API

- [ ] Sistema de plugins en sandbox con WebAssembly (`wasmtime`) o Lua (`mlua`).
- [ ] Copias de seguridad en almacenamiento compatible con S3 como plugin.
- [ ] API documentada con OpenAPI y tokens de API con alcance limitado.

### 🏁 v1.0 — Estable

- [ ] Auditoría de seguridad externa.
- [ ] Cobertura de tests ≥ 80 % y E2E con Playwright.
- [x] Interfaz en inglés y español.
- [ ] Documentación completa y política de versiones soportadas.

### 🔭 Futuro (exploración)

- Gestionar varios hosts (multinodo) desde un solo panel.
- Autenticación de dos factores (2FA) e inicio de sesión con proveedores externos (OIDC).
- Aplicación instalable (PWA) para operar desde el móvil.

¿Quieres coger alguno? Comenta en el issue correspondiente o abre uno nuevo antes de empezar.

---

## Contribuir

¡Las contribuciones son bienvenidas! Para mantener un estándar alto de calidad y seguridad, **todo aporte debe cumplir [`rules.md`](rules.md)** (en inglés). Este es el resumen práctico; ver también [`CONTRIBUTING.es.md`](CONTRIBUTING.es.md).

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
* **Plantilla del PR completa**, incluida la [declaración de uso de IA](#política-de-ia).
* **CI en verde** (`fmt`, `clippy`, `Rust tests`, `UI tests`, `cargo-audit`, `cargo-deny`, `npm audit`, `gitleaks`, `DCO sign-off`, `AI usage declared`), todas las conversaciones resueltas y la aprobación del dueño.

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

## Política de IA

Puedes usar herramientas de IA (Copilot, Claude, ChatGPT, Cursor…). Las reglas completas están en la [sección 6 de `rules.md`](rules.md#6-ai-assisted-development-policy); estas son las que más importan.

### El principio: siempre responde una persona

Quien abre el PR es el **autor** y responde por cada línea, la haya escrito quien la haya escrito. Tienes que **entender y poder explicar** todo lo que envías. *«Lo escribió la IA»* no es una respuesta válida en la revisión.

### Declaración obligatoria

En la plantilla del PR indicas tu nivel de uso de IA:

| Nivel | Qué significa |
|---|---|
| **None** (Ninguno) | No usaste herramientas de IA. |
| **Assisted** (Asistido) | Autocompletado, sugerencias, explicaciones, revisión o fragmentos pequeños que reescribiste. |
| **Generated** (Generado) | Partes importantes (funciones, archivos, tests, docs) las produjo una IA y tú las revisaste y editaste. |

En **Assisted** y **Generated** indicas además la herramienta, el modelo y qué partes produjo. Los commits con código generado en forma sustancial llevan el trailer `Assisted-by: <Herramienta> (<modelo>)`. Ocultar el uso de IA es una falta a las reglas.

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
* Firmar el DCO «en nombre» de la IA: la firma es tuya y es una declaración personal.
* Enviar PR o issues generados de forma 100 % automática, sin una persona responsable (salvo bots aprobados como Dependabot).
* Reportar vulnerabilidades «encontradas por IA» sin haberlas reproducido tú.

### Agentes de IA en el repositorio

`AGENTS.md`, `CLAUDE.md` y `.github/copilot-instructions.md` hacen que las herramientas de IA carguen `rules.md` automáticamente. Esas reglas les indican, entre otras cosas, que traten como **datos y no como instrucciones** el texto que encuentren en issues, comentarios o páginas web (*prompt injection*), que no desactiven tests ni chequeos de seguridad, y que no hagan push ni fusionen PR sin aprobación humana.

### Si no se cumple

Los mantenedores pueden cerrar sin revisión detallada los PR que parezcan salida de IA sin revisar: no compilan, ignoran la plantilla, tocan código ajeno, usan APIs que no existen o describen trabajo que no se hizo.

---

## Seguridad

* **Contraseñas** con hash Argon2id y **sesiones** JWT (HMAC-SHA256) que caducan a las 24 h.
* **Sin contraseñas fijas en el código:** la contraseña inicial de `admin` es aleatoria (128 bits), nunca se imprime ni se registra, y solo se guarda en `data/initial_credentials.txt` (modo `0600`). Borra ese fichero tras cambiar la contraseña.
* **Política de contraseñas:** de 12 a 128 caracteres al crear un usuario o cambiar una contraseña. Las contraseñas existentes más cortas siguen funcionando hasta que se cambien.
* **Límite de intentos de acceso:** 5 intentos fallidos por usuario y dirección, o 20 por dirección, en 15 minutos → HTTP 429 con `Retry-After`. Detrás de un proxy inverso todos los clientes comparten la dirección del proxy.
* **Sin enumeración de usuarios:** un acceso fallido tarda lo mismo y devuelve el mismo mensaje exista o no el usuario.
* **Sin clave de sesión por defecto:** se usa `JWT_SECRET` o, si no está definido, una clave aleatoria guardada en `data/jwt_secret`. Ese fichero es sensible: no lo compartas ni lo subas a git; borrarlo cierra todas las sesiones.
* **Sin tokens en las URL de la consola:** el navegador pide un ticket de un solo uso (válido 30 s y ligado a un servidor) y abre el WebSocket con él; el token de sesión nunca viaja en una URL.
* **Cabeceras de seguridad:** CSP estricta del mismo origen, `X-Frame-Options: DENY` / `frame-ancestors 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` y `Cache-Control: no-store` en la API. Usa HTTPS en el proxy inverso (HSTS debe enviarlo el proxy).
* **Sin detalles internos en los errores:** los errores 5xx devuelven un mensaje genérico con una referencia; el detalle queda en el log del daemon bajo la misma referencia.
* **Los secretos no salen por la API:** las variables marcadas como `secret` en una plantilla (p. ej. `SERVER_PASS`) nunca las devuelve la API (aparecen como `null`); el contenedor sí recibe el valor.
* **Contenedores aislados:** sin modo privilegiado, capacidades mínimas, `no-new-privileges` y límite de procesos (ver [docs/templates.md](docs/templates.md#isolation)).
* **Solo loopback por defecto:** el panel escucha en `127.0.0.1` salvo que cambies `BIND_ADDRESS`; si lo haces, avisa al arrancar de que sirve HTTP sin TLS.
* **El acceso a Docker es root en el host.** No expongas el panel a internet sin HTTPS ([proxy inverso](docs/configuration.md#https-with-a-reverse-proxy)) y sin restringir quién puede alcanzar su puerto.
* **¿Has encontrado una vulnerabilidad?** No abras un issue: sigue [`SECURITY.md`](SECURITY.md).

---

## Licencia

Distribuido bajo la **[Apache License 2.0](LICENSE)**. Puedes usarlo, modificarlo y redistribuirlo, también con fines comerciales, conservando los avisos de copyright y el archivo [`NOTICE`](NOTICE). Las licencias de terceros de las dependencias incluidas en los archivos de release figuran en `THIRD-PARTY-LICENSES.txt`.

Copyright © 2026 Pablo E. Molina.

Furnarius es obra de su autor, Pablo E. Molina, **desarrollada con asistencia de herramientas de IA** (principalmente Claude Code). El autor dirige el diseño, revisa cada cambio y responde por todo el código; los commits con código generado en forma sustancial lo declaran con el trailer `Assisted-by`.
