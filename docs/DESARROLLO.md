# Guía de desarrollo de Farrx

Para usar Farrx solo necesitas el [README](../README.md). Esto es para compilarlo, probarlo y publicarlo.

## Arquitectura

```
React + TypeScript + Tailwind (WebView2, sin acceso al sistema)
        │  invoke() restringido por capabilities de Tauri + CSP + isolation pattern
Núcleo Rust (src-tauri)  — Tauri 2
  ├─ PolicyEngine + ConfirmationBroker   ← decide qué se ejecuta
  ├─ AgentRunner + LlmProvider (Anthropic y cualquier API compatible con OpenAI, por HTTPS con streaming)
  ├─ SQLite local · claves cifradas con DPAPI · registro de acciones y de datos enviados
  ├─ herramientas: archivos, sistema, web, UI Automation, capturas/ratón/teclado
  ├─ conectores MCP (crate rmcp), rutinas, memoria, actualizador
  └─ bandeja, atajos globales, parada inmediata
Sidecar Node + Playwright (sidecar/, solo durante tareas web; usa Edge)
Worker de voz Node (voice/whisper.mjs: Whisper base local, solo CPU)
```

El WebView no tiene Node ni acceso al sistema: solo invoca los comandos listados en `src-tauri/capabilities`, y el *isolation pattern* (`isolation/`) rechaza cualquier otro. El protocolo del sidecar está en [`sidecar/PROTOCOL.md`](../sidecar/PROTOCOL.md).

## Estructura de carpetas

| Carpeta | Contenido |
|---|---|
| `src/` | Interfaz React: `pages/` (pantallas), `components/`, `lib/` (estado y utilidades) |
| `src/shared/` | Contrato UI ↔ núcleo: comandos (`commands.ts`) y tipos (`types.ts`) |
| `src-tauri/` | Núcleo Rust (`src/agent`, `policy`, `tools`, `browser`, `connectors`, `routines`, `memory`, `voice`, `updater`, `storage`, `llm`, `web_accounts`) |
| `isolation/` | Script del *isolation pattern* |
| `sidecar/` | Sidecar Node + Playwright del navegador (con su `package.json` y pruebas) |
| `voice/` | Worker de voz Node (Whisper) con sus pruebas |
| `scripts/` | `build-app.ps1`, `prepare-resources.ps1`, `release.ps1`, `smoke-install.ps1` |
| `tests/` | Pruebas de la interfaz (Vitest). Las del núcleo están en `src-tauri` (`cargo test`) |
| `.github/workflows/release.yml` | Publicación opcional en GitHub Actions (manual) |
| `odd/tasks/farrx.md` | [Especificación y seguimiento por fases](../odd/tasks/farrx.md) |

## Requisitos

**Compilar solo es posible en Windows.**

- [Node.js](https://nodejs.org) 22.12 o superior (el instalador empaqueta la copia de `node.exe` que tengas al compilar)
- [Rust](https://rustup.rs), toolchain `stable-x86_64-pc-windows-msvc`
- Microsoft C++ Build Tools con **«Desarrollo para el escritorio con C++»**:
  `winget install --id Microsoft.VisualStudio.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"`
- WebView2 Runtime (incluido en Windows 11) y Microsoft Edge (para las pruebas web)

## Preparación

```powershell
git clone https://github.com/JRJ24/farrx.git
cd farrx
npm install
npm --prefix sidecar install
npm --prefix sidecar run build
npm --prefix voice install
```

## Ejecutar en desarrollo

```powershell
npm run app:dev        # abre Farrx con recarga en caliente
```

En desarrollo hace falta Node (`FARRX_NODE`, si no `node` del PATH); el sidecar se busca en `FARRX_SIDECAR` y, si no, en las carpetas del repositorio (`sidecar/dist`); el worker de voz en `FARRX_VOICE_WORKER` y, si no, en `voice/whisper.mjs`. Las compilaciones de desarrollo no tocan el inicio de Windows y muestran «no configurado» en Actualizaciones si falta la clave pública.

## Pruebas

Todo junto (typecheck + Vitest + `cargo test`):

```powershell
npm run test:all
```

O por separado:

| Comando | Qué prueba |
|---|---|
| `npm run typecheck` | TypeScript estricto |
| `npm test` (`npx vitest run`) | Interfaz (Vitest) |
| `npm run test:rust` (`cargo test --manifest-path src-tauri/Cargo.toml`) | Núcleo: permisos, almacenamiento, agente, herramientas, e2e web con Edge sin ventana |
| `npm --prefix sidecar test` | Sidecar (compila y ejecuta con `node --test`; incluye `session_probe` con páginas locales en 127.0.0.1) |
| `npm --prefix voice test` | Worker de voz |

`test:all` **no** incluye las pruebas del sidecar ni de voz: ejecútalas aparte.

**Pruebas `#[ignore]`** (no corren por defecto):

```powershell
# Abre y cierra el Bloc de notas real (UI Automation + captura)
cargo test --manifest-path src-tauri/Cargo.toml --lib live_notepad -- --ignored
# Descarga el modelo real de voz (~80 MB); necesita Node y `npm --prefix voice install`
cargo test --manifest-path src-tauri/Cargo.toml voice_real_model -- --ignored
```

## Empaquetado

```powershell
npm run app:build
```

`scripts/build-app.ps1` ejecuta `scripts/prepare-resources.ps1` (arma `src-tauri/target/resources-staging/` con `node/`, `sidecar/` y `voice/`) y luego `tauri build` con una configuración superpuesta. Genera `src-tauri/target/release/bundle/nsis/Farrx_<versión>_x64-setup.exe` (NSIS, español, por usuario, ≈ 58 MB; ≈ 218 MB instalado). La primera compilación tarda ≈ 15 min y necesita varios GB libres en `C:`.

Parámetros de `build-app.ps1` (p. ej. `npm run app:build -- -Release`): `-Release` (además genera el paquete de actualización firmado; ver abajo) y `-KeyFile` (clave privada; por defecto `%USERPROFILE%\.tauri\farrx-updater.key`). `prepare-resources.ps1` acepta `-NodeExe` (ruta a otro `node.exe`).

Prueba rápida del instalador (cierra Farrx antes; instala en silencio en una carpeta temporal, abre con `--minimized`, comprueba y desinstala):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/smoke-install.ps1
```

(parámetro opcional `-Seconds`, por defecto 10).

## Publicar una versión

**Una sola vez: clave del actualizador** (con contraseña):

```powershell
npx tauri signer generate -w $env:USERPROFILE\.tauri\farrx-updater.key
```

Copia la clave **pública** (`.pub`) a `src-tauri/updater.pub` (se sube al repositorio; `build-app.ps1` la pasa a la compilación). **Guarda la clave privada y su contraseña**: si las pierdes, las apps instaladas no podrán actualizarse y habrá que reinstalar a mano. Nunca subas la privada.

**Cada versión:**

1. Sube la versión en `package.json` (`tauri.conf.json` la lee de ahí; el script no la cambia).
2. Ejecuta:
   ```powershell
   npm run app:release -- -Repo JRJ24/farrx -Notes "Qué cambió"
   ```
   Pide la contraseña (o usa `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; la clave privada puede ir en `TAURI_SIGNING_PRIVATE_KEY` o en `-KeyFile`). Falla con un mensaje claro si falta `updater.pub` o la clave.
3. Genera en `src-tauri/target/release/bundle/nsis/` el instalador, su `.sig` y `latest.json`, e **imprime el comando `gh release create vX.Y.Z …`**. Ejecútalo tú: el script no publica nada.

El endpoint del actualizador es `https://github.com/JRJ24/farrx/releases/latest/download/latest.json` (`src-tauri/tauri.conf.json` → `plugins.updater.endpoints`).

**GitHub Actions (opcional):** `.github/workflows/release.yml` hace lo mismo desde *Actions → Release → Run workflow*, con los *Actions secrets* `TAURI_SIGNING_PRIVATE_KEY` y `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. No se ejecuta solo. Para **subir** ese archivo a GitHub, el token que uses con `git push` necesita el *scope* `workflow`; sin él el push se rechaza.

## Firma de código (más adelante)

Hoy el instalador no está firmado (aviso de SmartScreen). Para firmar, define `FARRX_SIGN_COMMAND` antes de compilar, con `%1` como el archivo a firmar; se pasa a `bundle.windows.signCommand`:

```powershell
$env:FARRX_SIGN_COMMAND = 'signtool sign /sha1 <huella> /fd sha256 /tr http://timestamp.digicert.com /td sha256 %1'
npm run app:build
```

Vacía = sin firmar. Con un certificado **OV** la reputación de SmartScreen se gana con el tiempo; **EV** la da al instante. Microsoft Artifact Signing solo está disponible en algunos países; revisa su disponibilidad antes de planearlo.

## Licencias de lo redistribuido

El instalador incluye Node.js (MIT), Playwright (Apache-2.0), onnxruntime (MIT) y `@huggingface/transformers` (Apache-2.0). El modelo Whisper no va incluido: lo descarga cada usuario.

## Proveedores de IA (S28)

Todo pasa por el trait `LlmProvider` (`src-tauri/src/llm/`):

| Archivo | Papel |
|---|---|
| `anthropic.rs` | API nativa de Anthropic (Messages + SSE) y lista de modelos |
| `openai.rs` | API *Chat Completions* compatible con OpenAI: SSE, `tools`/`tool_calls` (argumentos JSON acumulados por `index`), resultados como mensajes `role: tool`. Un resultado con imagen añade un mensaje `user` con `image_url` (data URL) justo después, porque los mensajes `tool` no llevan imágenes. Uso desde `stream_options.include_usage`; si el servidor no lo admite se reintenta sin él y se **estima** el uso (marcado `estimated`) |
| `presets.rs` | Proveedores (id, nombre, URL base, clave, local, documentación) y reglas de URL base: solo `https` (`http` solo a `localhost`/`127.0.0.1`), sin credenciales, sin `?` ni `#` |
| `configured.rs` | El proveedor real del agente: lee proveedor/modelo de los ajustes en cada llamada, elige el backend y la clave, lista modelos, *Probar conexión* (herramienta ficticia `ping`) y guarda en caché los precios en vivo de OpenRouter |
| `pricing.rs` | Precio por millón de tokens: **usuario > local (0) > en vivo (OpenRouter) > tabla > conservador (15/75)**. La tabla cita fuente y fecha |
| `capabilities.rs` | Si un modelo acepta imágenes (`None` = desconocido). El runner rechaza `screen_capture` si es `Some(false)` |

Claves: `SecretStore::{set,clear,has,llm}_key(provider)`. Anthropic reutiliza el archivo original `api-key.bin` (las claves anteriores siguen funcionando); el resto usa un secreto con nombre `llm.<id>.apiKey` (DPAPI). Las claves nunca se devuelven a la UI (`llm_key_status` solo dice cuáles existen).

Comandos nuevos (contrato en `src/shared/commands.ts`): `llm_providers`, `llm_key_status`, `llm_set_key`, `llm_clear_key`, `llm_list_models`, `llm_test`, `llm_price`. `settings_update` acepta `provider`, `model`, `baseUrl` (solo Personalizado) y `modelPrices`, y rechaza cambiar proveedor/modelo/URL mientras hay una tarea en curso.

Pruebas: `llm/tests.rs` usa `llm/testing.rs`, un servidor HTTP local (127.0.0.1) que imita una API compatible con OpenAI; el runner se prueba de extremo a extremo contra él. Para añadir un proveedor compatible basta una entrada en `PRESETS` (y, si procede, precios en `pricing.rs` y reglas de imágenes en `capabilities.rs`).

Fuentes comprobadas (2026-12-31): platform.openai.com/docs/api-reference/chat y /docs/pricing, ai.google.dev/gemini-api/docs/openai y /pricing, openrouter.ai/docs/api-reference/overview y `/api/v1/models`, console.groq.com/docs/openai, docs.mistral.ai/api, api-docs.deepseek.com, docs.x.ai, docs.ollama.com/api/openai-compatibility, lmstudio.ai/docs/developer/openai-compat.

## Cuentas web (Conectores, S29)

El inicio de sesión ya no está en *Configuración*: vive en **Conectores → Cuentas web** (`src/components/WebAccountsSection.tsx`, ayudas puras en `src/lib/webAccounts.ts`). Configuración solo deja una línea que remite allí.

| Pieza | Papel |
|---|---|
| `src-tauri/src/web_accounts/mod.rs` | Servicio: los 4 servicios integrados (Gmail, Drive, Asana, WhatsApp Web; id = `gmail`, `drive`, `asana`, `whatsapp`) más los sitios del usuario (id UUID). `add` valida (solo https, sin credenciales, dominio válido, guardia de compras/banca con `blockedDomains`, nombres y hosts únicos), guarda la cuenta **y** añade el host a `allowedDomains` con el nivel elegido por la vía validada de `SettingsRepo` (si eso falla, no queda la cuenta). `allow_domain` deja WhatsApp siempre en solo lectura. `remove` puede quitar también el dominio. |
| `src-tauri/src/storage/web_accounts.rs` | Tablas `web_accounts` (solo sitios del usuario) y `web_account_status` (último estado y hora de todas las cuentas); migración 4. Nunca guarda cookies ni contenido de páginas |
| `BrowserBridge::open_login` | Edge normal (sin automatización) con el perfil dedicado, **directamente en la URL del servicio**. Si la ventana ya está abierta, un segundo `msedge.exe` con el mismo perfil entrega la URL a esa ventana |
| `BrowserBridge::probe_session` | Arranca un sidecar efímero (`--headless`; para WhatsApp `--offscreen`: con ventana pero fuera de pantalla y minimizada, porque WhatsApp Web rechaza el modo sin ventana), pide `session_probe` y lo cierra. Rechaza con «ventana de inicio de sesión abierta» o «navegador en uso» |
| `sidecar/src/probe.ts` | `classify` (decisión pura, probada con tablas) y `collectSignals` (solo booleanos de la página). Detalle y heurísticas en `sidecar/PROTOCOL.md` |

Comandos: `web_accounts_list`, `web_accounts_add`, `web_accounts_remove`, `web_accounts_open_login`, `web_accounts_verify`, `web_accounts_allow_domain` (`browser_open_login` se mantiene, sin uso desde la interfaz). Al cerrarse la ventana de inicio de sesión el núcleo emite `web-accounts-login-closed` con los ids abiertos y la interfaz ejecuta *Verificar* en cada uno. *Verificar* se rechaza mientras el runner tiene una tarea en curso.

Pruebas: `web_accounts/tests.rs` y `browser/tests.rs` usan `browser/testdata/fake_sidecar.cjs` (responde `session_probe` según `FAKE_PROBE`/`FAKE_PROBE_ERR` y registra sus argumentos en `FAKE_ARGV_LOG`) y `fake_edge.cmd` (registra los argumentos de Edge). `sidecar/test/probe.test.ts` simula los servicios con rutas y redirecciones de un servidor local; nunca se contactan sitios reales.
