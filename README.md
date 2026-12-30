# Farrx

Asistente personal de escritorio para **Windows 11**. Recibe instrucciones en español y las ejecuta en tu PC y en tus aplicaciones web, con permisos que **impone el código**, no el modelo.

> Estado: **Fase 1 (base)** — app, chat con Claude, permisos, registro de acciones y botón de parada.
> En esta fase el agente **todavía no tiene herramientas sobre el PC ni la web**: solo puede planificar, informar progreso y preguntarte. Archivos, apps y comandos llegan en la Fase 2; navegador y apps web en la Fase 3.

## Arquitectura

```
React + TypeScript + Tailwind (WebView2, sin acceso al sistema)
        │  invoke() restringido por capabilities de Tauri + CSP + isolation pattern
Núcleo Rust (src-tauri)
  ├─ PolicyEngine + ConfirmationBroker   ← decide qué se ejecuta
  ├─ AgentRunner + LlmProvider (Claude por HTTPS con streaming)
  ├─ SQLite local · claves cifradas con DPAPI · registro de acciones y de datos enviados
  └─ bandeja, atajos globales, parada inmediata
Sidecar Node + Playwright (Fase 3, solo durante tareas web)
```

| Carpeta | Contenido |
|---|---|
| `src/` | Interfaz React (pantallas, estado del chat, cliente de comandos) |
| `src/shared/` | Contrato UI ↔ núcleo: comandos (`commands.ts`) y tipos (`types.ts`) |
| `src-tauri/` | Núcleo Rust: agente, permisos, almacenamiento, seguridad |
| `isolation/` | Script del *isolation pattern*: solo deja pasar los comandos del contrato |
| `tests/` | Pruebas de la interfaz (Vitest). Las del núcleo están en `src-tauri` (`cargo test`) |
| `odd/tasks/farrx.md` | Especificación y seguimiento por fases |

## Requisitos (para compilar)

- Windows 11
- [Node.js](https://nodejs.org) 22.12 o superior
- [Rust](https://rustup.rs) (toolchain `stable-x86_64-pc-windows-msvc`)
- Microsoft C++ Build Tools con **"Desarrollo para el escritorio con C++"**:
  `winget install --id Microsoft.VisualStudio.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"`
- WebView2 Runtime (ya viene con Windows 11)

## Instalación y uso en desarrollo

```powershell
git clone <repo> farrx
cd farrx
npm install
npm run app:dev        # abre Farrx con recarga en caliente
```

Pruebas:

```powershell
npm run typecheck      # TypeScript estricto
npm test               # pruebas de la interfaz (Vitest)
npm run test:rust      # pruebas del núcleo: permisos, almacenamiento, agente
npm run test:all       # todo lo anterior
```

Instalador para compartir (la Fase 5 lo completa con firma y actualizaciones):

```powershell
npm run app:build      # genera src-tauri\target\release\bundle\nsis\Farrx_x.y.z_x64-setup.exe
```

Quien lo reciba solo ejecuta el `.exe`. Sin certificado de firma, Windows SmartScreen muestra "Windows protegió su PC": **Más información → Ejecutar de todas formas**. Cada persona usa su propia clave de API, su propia configuración de permisos y sus propios datos (nada tuyo viaja en el instalador).

## Primer uso

1. Abrí Farrx (`Ctrl+Alt+Espacio` muestra u oculta la ventana; también desde el icono de la bandeja).
2. **Configuración → Clave de API**: pegá tu clave de Anthropic. Se cifra con DPAPI (el cifrado de Windows) y nunca vuelve a mostrarse ni sale hacia la interfaz.
3. **Permisos**: agregá las carpetas, apps y dominios que Farrx puede usar. Por defecto **no hay nada permitido**.
4. Escribí una instrucción en el chat.

## Seguridad

| Nivel | Ejemplos | Qué pasa |
|---|---|---|
| Lectura | leer, listar, buscar | Automático **solo** dentro de carpetas/dominios permitidos |
| Modificar | crear, mover, renombrar | Según tu configuración (por defecto: confirmar). Si la tarea leyó contenido externo, siempre confirma |
| Peligroso | borrar, enviar, publicar, instalar, ejecutar comandos | **Siempre** pide confirmación |
| Bloqueado | compras, pagos, banca | Nunca se ejecuta, aunque el dominio esté permitido |

- **La confirmación la exige el código**: el núcleo Rust no ejecuta la herramienta hasta que apretás *Aprobar* en el diálogo, que muestra la acción exacta, el destino y los parámetros. Rechazar, cerrar con Escape, detener o dejar pasar 5 minutos equivale a *no*.
- **Lista permitida**: rutas normalizadas (sin `..`, sin rutas UNC ni de dispositivo, sin flujos alternativos), apps por nombre, dominios por host (los subdominios cuentan; los parecidos no). WhatsApp Web se configura como **solo lectura**.
- **Prompt injection**: el contenido de webs, correos y archivos llega al modelo marcado como `<datos_no_confiables>`; además, una vez que la tarea leyó contenido externo, toda modificación requiere confirmación. Ningún prompt hace al modelo 100 % inmune: la garantía la dan los controles del código.
- **Contraseñas**: Farrx no pide, lee ni guarda contraseñas; los secretos detectados se ocultan antes de enviarse al modelo o al registro.
- **Datos enviados**: cada envío a la API queda en *Actividad → Datos enviados* (tamaño de texto, imágenes) y se avisa en el chat; las capturas se destacan.
- **Parada inmediata**: botón *Detener*, menú de la bandeja *Detener todo* o `Ctrl+Alt+X` cancelan la tarea en curso y rechazan las confirmaciones pendientes.
- **Registro**: *Actividad → Acciones* muestra cada decisión (permitida, confirmada, rechazada, denegada). La tabla es de solo agregado: la base de datos rechaza modificarla o borrarla.
- **Escritorio**: el WebView no tiene Node ni acceso al sistema; solo puede invocar los comandos listados en `src-tauri/capabilities`, y el *isolation pattern* rechaza cualquier otro. CSP estricta.

## Configuración

| Opción | Por defecto | Dónde |
|---|---|---|
| Modelo | `claude-sonnet-5-6` (también `claude-opus-5-6`, `claude-haiku-5-5`, `claude-fable-5-2`) | Configuración |
| Máximo de pasos por tarea | 40 | Configuración |
| Gasto máximo por tarea | US$ 1 | Configuración |
| Modificar | Confirmar | Permisos |
| Tema | Sistema | Configuración |
| Atajos | `Control+Alt+Space` (mostrar), `Control+Alt+X` (detener) | Configuración |

Los datos viven en `%APPDATA%\com.farrx.app` (base SQLite y clave cifrada).

## Funciones pendientes (no simuladas)

| Función | Fase |
|---|---|
| Archivos, apps, comandos, portapapeles, notificaciones | 2 |
| Navegador (Edge, perfil dedicado), Gmail, Drive, Asana, WhatsApp (solo lectura), conectores MCP/API | 3 |
| Rutinas programadas, memoria editable, voz | 4 |
| Control visual (UI Automation, capturas, ratón/teclado), instalador firmado, actualizaciones | 5 |
