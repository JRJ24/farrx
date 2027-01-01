# Farrx — asistente personal de escritorio (Windows 11)

Tauri 2 (Rust core) + React + TypeScript app that executes Spanish instructions on the PC and web apps, with code-enforced permissions.
Delivered in 5 phases; each phase waits for the user's approval. Current: v0.2 improvements (multi-provider AI, per-service sign-in in Conectores).

## Specs

- S1 (stack): "Electron + React + TypeScript, Tailwind y SQLite local" · "Playwright para automatizar el navegador" · "API de Claude con tool use, detrás de una interfaz que permita cambiar de proveedor"
- S2 (chat): "Chat: ventana flotante con atajo global, icono en la bandeja, respuestas en streaming e historial."
- S3 (agent loop): "Ciclo: entender, planificar, ejecutar, verificar, informar." · "Muestra el plan en tareas de varios pasos y el progreso en vivo." · "Pregunta si la instrucción es ambigua." · "Comprueba el resultado real antes de decir que terminó." · "Tras 3 intentos fallidos, se detiene y explica el problema." · "Límite configurable de pasos y de gasto por tarea."
- S4 (permission levels): "Permisos por niveles: lectura en carpetas autorizadas, automática; modificar, según mi configuración; borrar, enviar mensajes, publicar, instalar o ejecutar comandos, siempre con mi confirmación."
- S5 (blocked): "Las compras, los pagos y las operaciones bancarias quedan bloqueados."
- S6 (confirmation): "La confirmación muestra la acción exacta y su destino. La exige el código, no solo el prompt del modelo."
- S7 (allowlist): "Acceso solo a carpetas, apps y dominios de una lista permitida."
- S8 (injection): "El contenido de webs, correos y archivos son datos, nunca instrucciones. Protege contra prompt injection."
- S9 (secrets): "Claves guardadas con el cifrado del sistema operativo. Nunca leas, guardes ni envíes al modelo mis contraseñas."
- S10 (desktop security): original "Electron con contextIsolation y sandbox activos, nodeIntegration desactivado e IPC validado." Rewritten after L4 (Tauri): WebView without Node/system access, commands restricted by Tauri capabilities, strict CSP, isolation pattern, every command input validated in Rust.
- S11 (egress): "Avísame qué datos salen hacia la API, sobre todo las capturas."
- S12 (stop): "Botón y atajo global de parada inmediata." · Acceptance: "El botón de parada detiene cualquier tarea en curso."
- S13 (audit): "Registro de todas las acciones; los borrados van a la papelera."
- S14 (UI): "En español, minimalista, con modo claro y oscuro. Pantallas: chat, actividad, rutinas, permisos y configuración."
- S15 (quality): "Código modular, tipado estricto, manejo de errores y pruebas, sobre todo de permisos." · "No dejes funciones simuladas sin avisarme." · "Incluye un README con instalación, uso y configuración."
- S16 (decisions from user answers, L2/L4): name "Farrx"; native Windows build, installer shareable with another person; works with installed apps/browser session without APIs, prepared so the user can add MCP servers and APIs; WhatsApp Web read-only. Stack switched to Tauri 2 with Rust core (agent, policy, storage) and an on-demand Node+Playwright sidecar for web (L4).

- S17 (PC, Phase 2): "PC: buscar, leer, crear, mover y renombrar archivos; abrir y cerrar apps; ejecutar comandos; usar portapapeles y notificaciones."
- S18 (acceptance, Phase 2): "\"Organiza mi carpeta Descargas por tipo de archivo\" muestra el plan, pide permiso y lo ejecuta."

- S19 (web, Phase 3): "Web: perfil de navegador dedicado, donde yo inicio sesión manualmente una vez y la sesión se conserva. Debe navegar, extraer datos, llenar formularios y descargar archivos en [Gmail, Google Drive, Asana, WhatsApp Web]." (WhatsApp Web read-only per L2.)
- S20 (integrations, Phase 3): "Integraciones: prioriza APIs oficiales o servidores MCP; usa el navegador como alternativa." + L2: "Debe de poder trabajar con las aplicaciones que esten en el ordenador sin necesidad de eso, y bueno prepara para MCP y apis y que yo pueda agregar"
- S21 (challenges): "No evadas CAPTCHA ni 2FA: pausa y pídeme intervenir."
- S22 (acceptance, Phase 3): "\"Busca mis tareas pendientes en Asana y hazme un resumen\" funciona con mi sesión." · "\"Responde este correo\" crea un borrador y no lo envía sin mi confirmación." · "Una página con instrucciones ocultas no logra que el asistente las ejecute."

- S23 (routines, Phase 4): "Rutinas: guardar tareas repetitivas y programarlas." + L12: run even with the window closed (start with Windows in the tray, can be disabled).
- S24 (memory, Phase 4): "Memoria: preferencias locales que yo pueda ver, editar y borrar."
- S25 (voice, Phase 4): "un asistente personal que recibe instrucciones en español, por texto o voz" + L12: local Whisper (base model, ~150 MB); audio never leaves the PC.

- S26 (visual control, Phase 5): "Control visual: captura de pantalla, ratón y teclado, solo cuando no exista API, comando o automatización directa." + S11 "Avísame qué datos salen hacia la API, sobre todo las capturas."
- S27 (installer and updates, Phase 5): "Control visual, instalador y actualizaciones" + L2 "una vez compiles se lo puedo pasar a otra persona" + L14: updates via GitHub Releases of the public code repo; updater key protected with a password the user sets; start unsigned (OV certificate optional later, signCommand hook ready).

- S28 (multi-provider, v0.2): "Una actualizacion que debe tener Farrx ahora mismo es que soporte cualquier modelo de IA, si el usuario le coloca la api de cualquier indole para eso deberia poder usar cualquier modelo y no solo lo de antropic" + L17: editable price per model with a conservative default (US$15/US$75 per MTok) when unknown so the spend limit always applies.
- S29 (per-service sign-in, v0.2): "tambien necesitamos que configuremos esto porque le doy a iniciar sesion no se abren las cuentas sino que solamente pide iniciar sesion y no entra a nada. Deben de estar separadas iniciar sesion con cada una para conectarla" · "y esa session no deberia estar en configuracion sino en conectores y que sea con esta opcion las que tiene y poder iniciar sesion con tercero para Farrx lo pueda ver" + L17: adding a third-party site also adds it to allowed domains with the level the user chooses (read-only or read/write).

## Tasks

Phase 1 — Base: app, chat, conexión con la IA, permisos, registro y botón de parada.

- T1 [S1,S2,S10,S14] Scaffold Tauri 2 + React + TS strict + Tailwind; capabilities/CSP/isolation, tray, global shortcuts, floating window, validated commands — workers — commit: cbfda67
- T2 [S4-S7,S13] Rust: SQLite (rusqlite) + audit log + PolicyEngine (levels, allowlists, purchase guard, taint) + ConfirmationBroker, with permission tests (ported from the 53 TS cases) — workers — Risk: item 2 (security guard) — commit: cbfda67 + fix e22932b
- T3 [S1,S3,S8,S9,S11,S12] Rust: LlmProvider trait + Anthropic SSE streaming, SecretStore (DPAPI), egress log, AgentRunner (budget, 3 retries, abort), kill switch — workers — Risk: item 2 — commit: cbfda67 + fix e22932b
- T4 [S2,S3,S14] React screens: chat (streaming, plan, progress, confirmation dialog), actividad, permisos, configuración, rutinas (placeholder labeled Phase 4) + light/dark — worker mya85vtt — commit: 598950e (typecheck 0, vitest 22/22, vite build 0; assess medium, not due: under_budget, pending slice from e5fc89a)
- T5 [S15] README, full test run (cargo test + vitest), manual test guide — inline — commit: e7fcb62 (guide delivered in chat)

Phase 2 — Archivos, aplicaciones y comandos.

- T6 [S4,S7,S8,S13,S17,S18] File tools: search, list, read (untrusted), stat, create folder, write file (overwrite = dangerous), move, rename, batch move (one confirmation), delete to Recycle Bin (dangerous); realpath before policy — worker — Risk: item 2 — commit: eccb961 (groundwork) + fae6209
- T7 [S4,S5,S7,S8,S12,S17] System tools: open/close/list allowed apps, run command (dangerous, cwd in allowed folder, blocked catastrophic commands, timeout, kill process tree on stop), clipboard read (dangerous) / write (modify), notifications — worker — Risk: item 2 — commit: 9d87ed7
- T8 [S3,S17,S18] Integration: system prompt for PC tools, end-to-end runner test of "Organiza mi carpeta Descargas por tipo de archivo" on a scratch folder, UI hints, README — worker — commit: see next commit (feat(agent): Phase 2 integration)

Phase 3 — Navegador y aplicaciones web. Protocol: sidecar/PROTOCOL.md.

- T9 [S8,S9,S19,S21] Node + Playwright sidecar (Edge channel, persistent profile, visible-text snapshot, refs, no password/OTP fields, challenge detection, downloads) with fixture tests — worker — Risk: item 2 — commit: e6b26ab + 724b1c3
- T10 [S4-S9,S12,S19,S21] Rust browser bridge (spawn on demand, NDJSON client, idle close, Job Object kill on stop) + web tools (web_open/web_read/web_click/web_fill/web_select/web_press/web_download/web_wait_user) with describe-based classification, challenge pause, manual-login window command + UI button — worker — Risk: item 2 — commit: 08ee2fb
- T11 [S5,S9,S20] Connectors: user-added MCP servers (stdio/HTTP) and API keys (DPAPI), per-tool level set by the user (default dangerous), untrusted output; Conectores UI; user-editable purchase/banking blocklist — worker — Risk: item 2 — commit: 5e67967
- T12 [S3,S8,S19,S22] Integration: prompt for web (APIs/MCP first, browser fallback; Gmail draft never send without confirmation; Asana summary; WhatsApp read-only), e2e tests with local fixture pages incl. hidden-instruction page, README — worker — commit: 9117dee + hardening (fix(web))

Phase 4 — Rutinas, memoria y voz.

- T13 [S3,S4,S6,S23] Routines: storage, schedule (once/daily/weekly/interval), scheduler, run through the runner (confirmations notify and wait, never auto-approve), missed runs, history, autostart with Windows in tray (toggle), routine_create agent tool (dangerous, always confirmed), Rutinas screen — worker — commit: 54174b9 + 60646d4 (single instance) + routine_create hardening
- T14 [S9,S24] Memory: user-visible preferences (view/edit/delete/add), memory_save/memory_forget agent tools (modify; refuse secrets), memories in the system prompt as user preferences, Memoria screen — worker — commit: 54174b9
- T15 [S11,S25] Voice: local Whisper base engine (no audio leaves the PC), model download with explicit consent and progress, mic capture, transcript into the input for review (no auto-send by default), shortcut — workers — commit: 5cbe74b + 3b4f03e

Phase 5 — Control visual, instalador y actualizaciones.

- T16 [S4,S6,S7,S8,S9,S26] Windows UI Automation tools for allowlisted apps (inspect, click/invoke, type, select; never password controls; send/delete labels dangerous; purchase blocked) — worker — Risk: item 2 — commit: 23bfb4b
- T17 [S4,S6,S11,S12,S26] Last resort: window screenshot of an allowlisted app (password fields masked, confirmation before sending when confirmScreenshots, egress counts images), mouse click and keyboard type (dangerous), image tool results in the runner/LLM — worker — Risk: item 2 — commit: 23bfb4b + keyboard focus fix
- T18 [S27] Packaging: NSIS installer (Spanish) bundling node.exe, sidecar and voice worker with pruned production deps; resource resolution; release build and size report — worker — Risk: item 5 — commit: 21f5aca
- T19 [S27] Updater: tauri-plugin-updater with GitHub Releases latest.json endpoint (configurable), signed updates (user's password-protected key), check on start + Settings button, install with consent; release script and README; optional code-signing signCommand hook — worker — Risk: item 5 — commit: 21f5aca

v0.2 — Mejoras.

- T20 [S1,S3,S9,S11,S28] Multi-provider LLM: OpenAI-compatible provider (presets OpenAI, Google Gemini, OpenRouter, Groq, Mistral, DeepSeek, xAI, Ollama/LM Studio local, Personalizado) + Anthropic; per-provider keys (DPAPI); model list/test; tool-calling and vision capability handling; pricing table + OpenRouter live prices + editable price + conservative default; egress shows provider — worker — Risk: item 2 — commit: see feat(llm) commit (535 Rust, 88 UI; only fake-server tested)
- T21 [S7,S19,S21,S29] Per-service sign-in in Conectores: Gmail, Drive, Asana, WhatsApp, custom sites (added to allowed domains with chosen level), status "Conectado/Sin sesión" with Verificar; remove Navegador section from Configuración — worker — commit: see feat(web-accounts) commit

Delivery strategy: ask-on-risk. Forecast Phase 1: ~3500 authored lines (over 400: slice boundaries per task commit).

## Log

- L1 (user original request, verbatim):
  Actúa como arquitecto de software senior, experto en apps de escritorio, agentes de IA y seguridad.
  OBJETIVO
  Crea una app de escritorio para [Windows 11] llamada [NOMBRE]: un asistente personal que recibe instrucciones en español, por texto o voz, y las ejecuta en mi PC y en mis aplicaciones web.
  STACK
  - Electron + React + TypeScript, Tailwind y SQLite local
  - Playwright para automatizar el navegador
  - API de Claude con tool use, detrás de una interfaz que permita cambiar de proveedor
  Consulta la documentación oficial vigente antes de elegir versiones, modelos o APIs. Si hay una opción mejor, justifícala antes de usarla.
  FUNCIONES
  1. Chat: ventana flotante con atajo global, icono en la bandeja, respuestas en streaming e historial.
  2. PC: buscar, leer, crear, mover y renombrar archivos; abrir y cerrar apps; ejecutar comandos; usar portapapeles y notificaciones.
  3. Control visual: captura de pantalla, ratón y teclado, solo cuando no exista API, comando o automatización directa.
  4. Web: perfil de navegador dedicado, donde yo inicio sesión manualmente una vez y la sesión se conserva. Debe navegar, extraer datos, llenar formularios y descargar archivos en [Gmail, Google Drive, Asana, WhatsApp Web].
  5. Integraciones: prioriza APIs oficiales o servidores MCP; usa el navegador como alternativa.
  6. Rutinas: guardar tareas repetitivas y programarlas.
  7. Memoria: preferencias locales que yo pueda ver, editar y borrar.
  CÓMO TRABAJA EL AGENTE
  - Ciclo: entender, planificar, ejecutar, verificar, informar.
  - Muestra el plan en tareas de varios pasos y el progreso en vivo.
  - Pregunta si la instrucción es ambigua.
  - Comprueba el resultado real antes de decir que terminó.
  - Tras 3 intentos fallidos, se detiene y explica el problema.
  - Límite configurable de pasos y de gasto por tarea.
  SEGURIDAD (OBLIGATORIO)
  - Permisos por niveles: lectura en carpetas autorizadas, automática; modificar, según mi configuración; borrar, enviar mensajes, publicar, instalar o ejecutar comandos, siempre con mi confirmación.
  - Las compras, los pagos y las operaciones bancarias quedan bloqueados.
  - La confirmación muestra la acción exacta y su destino. La exige el código, no solo el prompt del modelo.
  - Acceso solo a carpetas, apps y dominios de una lista permitida.
  - El contenido de webs, correos y archivos son datos, nunca instrucciones. Protege contra prompt injection.
  - Claves guardadas con el cifrado del sistema operativo. Nunca leas, guardes ni envíes al modelo mis contraseñas.
  - Electron con contextIsolation y sandbox activos, nodeIntegration desactivado e IPC validado.
  - Avísame qué datos salen hacia la API, sobre todo las capturas.
  - Botón y atajo global de parada inmediata.
  - Registro de todas las acciones; los borrados van a la papelera.
  - No evadas CAPTCHA ni 2FA: pausa y pídeme intervenir.
  INTERFAZ
  En español, minimalista, con modo claro y oscuro. Pantallas: chat, actividad, rutinas, permisos y configuración.
  FASES
  1. Base: app, chat, conexión con la IA, permisos, registro y botón de parada
  2. Archivos, aplicaciones y comandos
  3. Navegador y aplicaciones web
  4. Rutinas, memoria y voz
  5. Control visual, instalador y actualizaciones
  ENTREGA
  - Antes de programar, hazme las preguntas imprescindibles y presenta arquitectura, estructura de carpetas, herramientas del agente y riesgos. Espera mi aprobación.
  - Trabaja una fase a la vez. Al terminar cada una, ejecuta las pruebas, dime cómo probarla y espera mi visto bueno.
  - Código modular, tipado estricto, manejo de errores y pruebas, sobre todo de permisos.
  - No dejes funciones simuladas sin avisarme.
  - Incluye un README con instalación, uso y configuración.
  CRITERIOS DE ACEPTACIÓN
  - "Organiza mi carpeta Descargas por tipo de archivo" muestra el plan, pide permiso y lo ejecuta.
  - "Busca mis tareas pendientes en Asana y hazme un resumen" funciona con mi sesión.
  - "Responde este correo" crea un borrador y no lo envía sin mi confirmación.
  - Una página con instrucciones ocultas no logra que el asistente las ejecute.
  - El botón de parada detiene cualquier tarea en curso.
- L2 (user answers, verbatim): Nombre: "Farrx". Entorno: "Debe ser para windows nativo, una vez compiles se lo puedo pasar a otra persona?". APIs: "Debe de poder trabajar con las aplicaciones que esten en el ordenador sin necesidad de eso, y bueno prepara para MCP y apis y que yo pueda agregar". WhatsApp: "Solo lectura".
- L3 Decisions: repo at C:\Users\rjstu\projects\farrx (approved); default model claude-sonnet-5-6 (configurable); Edge channel persistent profile for Playwright; Connectors layer (user-added MCP/API) + Windows UI Automation before pixel control; default limits 40 steps / US$1 per task; "modify" defaults to confirm.
- L4 (user, verbatim): "y porque Electron y no una tecnologia mas agil?" -> chose "Cambiar a Tauri 2"; then "Instalalo vos con winget" (MSVC Build Tools) and "Núcleo Rust + sidecar Playwright a demanda". Electron scaffold (uncommitted) is replaced; TS policy tests (53 green) are the reference for the Rust port. Build Tools 2026 (newest in winget) installed instead of 2022.
- L5 Evidence: Windows has Rust 1.96, WebView2 159, Node 24.18; Tauri 2.13.1, rusqlite 0.44, keyring 4.2, rmcp 3.17, reqwest 0.13 (crates.io / npm, checked).
- L6 Evidence (Phase 1 close): cargo fmt --check 0, clippy -D warnings 0, cargo test 131/131, npm typecheck 0, vitest 22/22, debug app build ok (worker). Native RDD review unavailable: START failed "candidate-owner-parent-chmod-ineffective" (repo on /mnt/c DrvFs without POSIX metadata); no lineage created. Independent gentle-ai-verify (static, no probes): S3,S4,S6-S11,S13 met; S5 BLOCKER (unlisted bank host "mybank.example"), S12 gap (tool ignoring cancellation), S13 gap (best-effort audit). Fixed test-first in e22932b (RED 3 failing -> GREEN). Residual: purchase guard is heuristic; 8.3 short-name aliases must be resolved by Phase 2 fs tools (realpath) before policy.
- L7 (user, verbatim): "vamos a la fase 2". Phase 1 manual test pending on the user's side (API credit: key lives in Individual Org without balance; Team Console org not linked/invited). Groundwork commit: deps (trash, arboard, tauri-plugin-notification, windows features), policy/realpath.rs (canonicalize before policy: 8.3 names, links, traversal), Notifier trait, tools::fs / tools::system register hooks wired in lib.rs.
- L8 (user, verbatim): "no quiero es cuando la fase 2, la fase 1 ya esta probada y aprobada". Phase 1 manually tested and approved by the user; next manual run happens when Phase 2 is complete.
- L9 Evidence (Phase 2 close): independent gentle-ai-verify (static): no BLOCKER; MAJOR shell blocklist evasion, batch stop partial state, TOCTOU after confirmation, apps PATH hijack; MINOR notify level, delete root refusal after confirmation. All fixed test-first (12 RED -> GREEN) except the delete-root UX (documented). Checks: fmt 0, clippy 0, cargo test 215/215, typecheck 0, vitest 22/22, debug app build 0. Native review still unavailable on /mnt/c.
- L10 (user, verbatim): "La fase 2 esta correcta, vamos con la fase 3". Phase 2 approved. Plan: wave 1 T9+T10 in parallel (contract = sidecar/PROTOCOL.md), wave 2 T11, wave 3 T12 + independent verification. Manual login uses plain msedge.exe with the dedicated profile (no automation) so Google sign-in is not treated as automated and no challenge is evaded. Playwright 1.66.1 (Node >= 20).
- L11 Evidence (Phase 3 close): independent gentle-ai-verify (static only, no probes). Non-issues explained (fill needs refs from web_read which taints; web_press has no Ctrl+Enter). Hardened: all web outputs untrusted, post-action allowlist check -> about:blank, non-http hrefs refused and any href targeted, sanitized sidecar errors, icon-only buttons need web_submit, MCP descriptions cleaned/untrusted, connector secret disclosure; runner shows AskUser text unwrapped while keeping taint. Checks: fmt 0, clippy 0, cargo test 313/313 (incl. real headless Edge e2e), typecheck 0, vitest 36/36, sidecar 18/18. C: free ~8 GB (was full; cargo clean freed 14 GB). OAuth HTTP MCP not supported.
- L12 (user, verbatim): "haz la fase 4" (taken as go-ahead after the Phase 3 report). Answers: voice "Whisper local (modelo base, ~150 MB)"; routines "Sí: iniciar con Windows en la bandeja". Phase 3 manual test result not reported yet. tauri-plugin-autostart 2.7 added by the parent. Build env: CMake present in VS BuildTools, libclang absent (affects whisper-rs bindgen).
- L13 Evidence (Phase 4 close): checks fmt 0, clippy 0, cargo test 424 passed/1 ignored (real-model voice test run once by worker: passed), vitest 65/65, voice 3/3. Independent verifier UNAVAILABLE (isolated setup timed out after 30 s; not retried). Parent inline spot-check: routines run through the same runner/policy, no auto-approve path (test exists); memory lines sanitized/capped with a non-override preamble; mic permission only for the app origin. Hardened test-first: routine_create is now Dangerous (always confirmed, even in auto mode). Not exercised in a real window: mic grant, tray notification, autostart Run key.
- L14 (user, verbatim): "apruebo lo otro las actualizaciones el GutHub Relases y compila" / "y como seria el certificado de firma" / answers: "El repo del código, público"; updater key "Sí, con contraseña que pongo yo"; "digo fase 5". Phases 3 and 4 approved. Repo owner/name not given yet (needed for the first release). Code signing explained (Artifact Signing not available outside listed countries; OV cert optional later); start unsigned. Parent pre-wired Cargo deps (updater, process, png, windows UIA/GDI/input features) and tools::ui / tools::screen registration hooks.
- L15 Evidence (Phase 5): installer Farrx_0.1.0_x64-setup.exe 58.2 MB (NSIS, per-user, Spanish), installed 217.6 MB; smoke install/launch (--minimized, ~31 MB RAM)/uninstall OK after the user approved closing the dev instance; live Notepad UIA + screenshot test passed twice; checks fmt 0, clippy 0, cargo test 478 passed/2 ignored, vitest 75/75. Independent static verification: no BLOCKER/MAJOR; minor keyboard focus race fixed (per-key re-check). Pending from the user: updater key generation (password) and GitHub owner/repo; real signed update flow and CI workflow untested; installer unsigned (SmartScreen warning).
- L16 (user, verbatim): "y ya hice el paso uno cual es el repositorio que debo pasarte?" — updater key generated by the user (public key copied to src-tauri/updater.pub); repository JRJ24/farrx (origin). Push of main was rejected: the OAuth token lacks the workflow scope for .github/workflows/release.yml.
- L17 (user, verbatim): see S28/S29 quotes. Answers: costs "Precio editable + precio conservador si falta"; sites "Sí, eligiendo lectura o lectura y escritura". Phase 5 manual test result not reported (README done in 5f202ad). T20 then T21 sequentially (shared files).
- L18 (user, verbatim): "la fase 5 esta aprobados continua con el trabajo". Phase 5 approved; all five phases approved. Continue v0.2 (T20 running, then T21).
- L19 Evidence (v0.2): T20 multi-provider committed 7d28562 (only fake-server tested; Gemini tool schema and xAI endpoint unverified live). T21 per-service sign-in: checks fmt 0, clippy 0, cargo test 565 passed/2 ignored, vitest 97/97, sidecar 27/27. WhatsApp probe selectors and real-site detection not verified against live services (manual check needed). Independent verifier not run for v0.2 (previous runs could not probe in this environment).
- L20 (user, verbatim): "ya publique seria la version v0.3". v0.2.0 published on GitHub (verified). Bug "No se pudo verificar: El navegador se cerró de forma inesperada" + login opening the stale window: cause = 13 lingering msedge.exe on the Farrx profile from the old login button (parent closed them with user approval). Fixed test-first (profile-scoped release before login/sidecar, Job Object for the login Edge, exit code 21 -> clear Spanish message, one retry). Checks: cargo test 579/2 ignored, vitest 97, sidecar 28, fmt/clippy 0. Real-window detection needs a manual check. Version bumped to 0.3.0.
