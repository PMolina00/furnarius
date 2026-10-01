<!--
Gracias por contribuir. Completa todas las secciones: los PR con la plantilla incompleta no se revisan.
Thanks for contributing. Fill in every section: PRs with an incomplete template are not reviewed.
Reglas / Rules: rules.md
-->

## Descripción / Description

<!-- Qué cambia y por qué. / What changes and why. -->

Closes #

## Tipo de cambio / Type of change

- [ ] `fix` — corrección de bug / bug fix
- [ ] `feat` — funcionalidad nueva / new feature
- [ ] `refactor` / `perf` — sin cambio de comportamiento / no behavior change
- [ ] `docs` / `test` / `ci` / `build` / `chore`
- [ ] `security` — endurecimiento o corrección de seguridad / security hardening or fix
- [ ] Plantilla de juego nueva o modificada / new or changed game template
- [ ] ⚠️ Cambio incompatible / breaking change

## ¿Cómo se probó? / How was it tested?

<!-- Comandos, escenarios y arquitecturas probadas (x86_64, ARM64…). / Commands, scenarios and architectures tested. -->

## Uso de IA / AI usage (obligatorio / required)

<!-- Ver / See rules.md §6. Marca una sola opción. / Tick exactly one. -->

- [ ] **Ninguno / None** — no usé herramientas de IA / I did not use AI tools
- [ ] **Asistido / Assisted** — autocompletado, sugerencias, revisión o fragmentos que reescribí / autocomplete, suggestions, review or snippets I rewrote
- [ ] **Generado / Generated** — partes importantes las produjo una IA y las revisé / substantial parts were produced by an AI and reviewed by me

Herramienta(s) y modelo / Tool(s) and model:
Partes producidas por IA / AI-produced parts:

Si usaste IA / If you used AI:

- [ ] Entiendo cada línea de este PR y puedo explicarla / I understand every line of this PR and can explain it
- [ ] Verifiqué que las APIs, crates y paquetes usados existen y son los correctos / I verified that every API, crate and package used exists and is the right one
- [ ] No pegué secretos ni datos privados en la herramienta de IA / I did not paste secrets or private data into the AI tool

## Checklist

- [ ] Leí y cumplo [`rules.md`](https://github.com/PMolina00/GameServer/blob/main/rules.md) / I read and follow `rules.md`
- [ ] Todos mis commits están firmados (DCO, `git commit -s`) / All my commits are signed off
- [ ] `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings` y `cargo test --locked` pasan / pass
- [ ] `npm test` y `npm run build` (en `ui/`) pasan / pass
- [ ] Agregué o actualicé tests; los bugfix incluyen un test de regresión / I added or updated tests; bug fixes include a regression test
- [ ] Actualicé la documentación si cambia el comportamiento / I updated the docs if behavior changes
- [ ] Endpoints nuevos validan entradas y verifican autorización en el servidor / New endpoints validate input and enforce authorization server-side
- [ ] Dependencias nuevas justificadas, mantenidas y con licencia compatible (o ninguna) / New dependencies are justified, maintained and license-compatible (or none)
- [ ] No incluye secretos, datos personales ni archivos de `data/` / Contains no secrets, personal data or `data/` files
