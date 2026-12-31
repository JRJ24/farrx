# Farrx

Asistente personal de escritorio para **Windows 11**. Recibe instrucciones en español y las ejecuta en tu PC y en tus aplicaciones web, con permisos que **impone el código**, no el modelo.

> Estado: **Fase 3 (navegador y aplicaciones web)** — hecha, pendiente de tu aprobación. Incluye la Fase 2 (archivos, apps y comandos) y la Fase 1 (app, chat con Claude, permisos, registro de acciones y botón de parada).
> El agente puede usar tu navegador Edge con un perfil dedicado (Gmail, Drive, Asana, WhatsApp Web en solo lectura) y servidores MCP que tú añadas, siempre bajo los permisos que impone el código.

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

## Herramientas del PC (Fase 2)

| Herramienta | Nivel | Qué hace |
|---|---|---|
| `fs_list`, `fs_search`, `fs_stat` | Lectura | Listar, buscar y consultar archivos en carpetas permitidas |
| `fs_read` | Lectura | Lee texto; el contenido llega marcado como datos no confiables |
| `fs_create_folder`, `fs_write_new` | Modificar | Crear carpetas y archivos nuevos (nunca sobrescribe) |
| `fs_move`, `fs_rename` | Modificar | Mover y renombrar |
| `fs_move_batch` | Modificar | Mueve un lote de archivos con **una sola confirmación** (lista cada movimiento) |
| `fs_overwrite` | Peligroso | Sobrescribir un archivo existente (solo si lo pides) |
| `fs_delete` | Peligroso | Borrar: va a la **Papelera de reciclaje**, no se elimina para siempre |
| `apps_list_running` | Lectura | Apps en ejecución (resultado = datos no confiables) |
| `apps_open`, `apps_close` | Modificar | Abrir y cerrar apps de la lista permitida |
| `shell_run` | Peligroso | Comando de PowerShell en una carpeta permitida |
| `clipboard_read` | Peligroso | Leer el portapapeles: **siempre** pide confirmación |
| `clipboard_write`, `notify` | Modificar | Escribir en el portapapeles y mostrar un aviso |

Reglas de `shell_run`: siempre pide confirmación; el directorio de trabajo debe estar en una carpeta permitida; se bloquean comandos destructivos, de pago o de descarga y ejecución; tiene un tiempo máximo (60 s por defecto) y su salida se recorta a 20 KB; *Detener* mata el proceso y todos sus hijos.

### Probar «Organiza mi carpeta Descargas por tipo de archivo»

1. **Permisos → Carpetas permitidas → Añadir carpeta…** y elige tu carpeta Descargas (`C:\Users\<usuario>\Downloads`).
2. En el chat escribe: `Organiza mi carpeta Descargas por tipo de archivo`.
3. Farrx lista la carpeta, muestra el plan y pide **una** confirmación con todos los movimientos (origen → destino).
4. Al aprobar, mueve los archivos a subcarpetas, comprueba el resultado y te informa. Si rechazas, no se mueve nada.

## Navegador y apps web (Fase 3)

Farrx usa un **perfil de Edge propio** (`%APPDATA%\com.farrx.app\browser-profile`), manejado por un sidecar Node + Playwright que solo arranca durante tareas web (necesita Node.js instalado y `npm --prefix sidecar run build`).

**Iniciar sesión una sola vez**: **Configuración → Navegador → «Iniciar sesión en mis cuentas»** abre Edge normal (sin automatización) con ese perfil. Entra tú a Gmail, Drive, Asana y WhatsApp Web (escaneando el QR) y ciérralo; la sesión se conserva. Farrx nunca ve ni escribe contraseñas ni códigos de verificación. Mientras esa ventana está abierta, las herramientas web esperan. Después añade los dominios en **Permisos** (`mail.google.com`, `drive.google.com`, `app.asana.com`, `web.whatsapp.com` en **solo lectura**).

Primero se usan los **Conectores** (`mcp_*`) si existe uno para el servicio; si no, el navegador.

| Herramienta | Nivel | Qué hace |
|---|---|---|
| `web_open`, `web_read` | Lectura | Abrir una URL permitida y leer el texto visible (llega como `<datos_no_confiables>`) |
| `web_navigate` | Lectura | Solo **navega**: abre enlaces, chats, filas, pestañas y opciones. Rechaza formularios, campos y botones de acción (enviar, borrar, archivar, seguir…). Es lo único que sirve en sitios de solo lectura |
| `web_click`, `web_fill`, `web_select`, `web_press`, `web_download` | Modificar | Interactuar; en una página leída hay que confirmar. Las descargas van a una carpeta permitida y nunca sobrescriben |
| `web_submit` | Peligroso | Enviar, publicar, eliminar o aceptar: **siempre** pide confirmación |
| `web_wait_user` | Lectura | Pausa y te pide actuar en el navegador |

**Qué puede hacer en cada app**
- **Gmail**: leer correos y preparar respuestas como **borrador** (Gmail lo guarda solo). No envía nada si no lo pides; incluso entonces verás la confirmación con la acción exacta.
- **Drive**: navegar, leer y descargar archivos a una carpeta permitida.
- **Asana**: leer *Mis tareas* y resumirlas; crear o cambiar tareas pide confirmación.
- **WhatsApp Web (solo lectura)**: abrir chats y leerlos. No escribe, no envía y no responde.

**Confirmaciones y bloqueos**: enviar y publicar **siempre** piden confirmación; las compras, pagos y operaciones bancarias están **bloqueadas** (texto de los botones, URLs y la lista *Bloqueados siempre* de Permisos).

**CAPTCHA, 2FA e inicio de sesión**: si la página los pide, la tarea se pausa (*esperando al usuario*), el navegador pasa al frente y Farrx te lo explica; lo resuelves tú y escribes «continúa». Farrx nunca intenta evadirlos.

**Ejemplos para probar**
- `Busca mis tareas pendientes en Asana y hazme un resumen`
- `Responde este correo diciendo que mañana lo reviso` (deja un borrador; no lo envía)
- `Resume el último chat de WhatsApp con Ana`

**Limitaciones**
- El filtro de texto oculto (CSS, `aria-hidden`, fuera de pantalla, mismo color que el fondo) es de **mejor esfuerzo**: la defensa real es que todo lo web llega como datos y que el código exige confirmación tras leer contenido externo.
- Si Gmail, Asana o WhatsApp cambian su interfaz, los flujos pueden dejar de funcionar y habrá que ajustarlos.
- Los servidores MCP por HTTP con OAuth todavía no están soportados (solo clave de API *bearer*).
- Las pruebas de extremo a extremo usan páginas locales y Edge sin ventana (`cargo test e2e_web`, solo Windows); no se prueban contra Gmail, Asana ni WhatsApp reales.

## Conectores (MCP y APIs)

Pantalla **Conectores**: tú añades servidores [MCP](https://modelcontextprotocol.io) y el asistente los prefiere al navegador. El asistente **no puede** añadir ni cambiar conectores.

- **Programa local (stdio)**: *Programa* + *Argumentos* (uno por línea) + variables de entorno. El programa es la ruta **absoluta** de un `.exe`, `.cmd` o `.bat` que existe, o uno de `npx`, `node`, `uvx`, `python`, que Farrx busca solo en carpetas de instalación fijas (`Program Files\nodejs`, `%USERPROFILE%\.local\bin`, `%USERPROFILE%\.cargo\bin`, `Python3*`), nunca en el directorio actual ni en un `PATH` arbitrario. Nunca es una línea de shell: se rechazan rutas relativas, UNC y `& | < > ^ % ! " ; \``. El proceso arranca con un entorno limpio (sin las variables de Farrx) y se cierra, con todo su árbol de procesos, al desactivar o quitar el conector, al pulsar *Detener* durante una llamada y al salir de la app.
- **Servicio web (HTTP)**: URL `https://` (Streamable HTTP) y, si hace falta, una clave de API (*bearer*).
- **Claves**: se guardan cifradas con Windows (DPAPI), son de solo escritura y la pantalla solo muestra «configurada». No aparecen en el registro, en los datos enviados ni en lo que ve el modelo.
- **Herramientas**: *Probar conexión* lista las herramientas; cada una se ofrece al asistente como `mcp_<conector>_<herramienta>`. El nivel lo eliges **tú** por herramienta: *Leer*, *Modificar*, *Preguntar siempre* (por defecto) o *Bloqueada*. Las anotaciones del servidor (`readOnlyHint`, `destructiveHint`) solo se muestran como sugerencia: el servidor no es de confianza. Cambiar el programa o la URL de un conector reinicia sus niveles a *Preguntar siempre*.
- **Confianza**: Un conector recibe las claves que le configures y puede usarlas o enviarlas a su servicio: agrega solo conectores en los que confíes.
- **Datos, no instrucciones**: lo que responde un servidor llega al modelo como `<datos_no_confiables>` y marca la tarea como «con contenido externo».
- **Compras**: los argumentos de cada llamada pasan por la guarda de compras/pagos/banca (texto y URLs); la lista integrada más tus *Bloqueados siempre* (Permisos) siempre se aplican.
- Las conexiones son perezosas (la primera tarea que las necesita o *Probar conexión*), cada llamada tiene un tiempo máximo de 60 s y se cancela con *Detener*.

## Rutinas y memoria (Fase 4)

**Rutinas** (pantalla *Rutinas*): una instrucción que Farrx ejecuta sola con un horario: una vez, cada día, ciertos días de la semana o cada N minutos (mínimo 15). Puedes crearlas en la pantalla o pidiéndolo en el chat («guarda esto como rutina cada lunes a las 9»; la herramienta `routine_create` es de nivel *Peligroso*: siempre pide confirmación, incluso en modo automático, y la confirmación muestra el nombre, la instrucción y el horario exactos). El asistente solo puede crear y listar rutinas; **borrarlas, desactivarlas y ejecutarlas ahora** solo lo haces tú.
- Se ejecutan con el **mismo agente**, los mismos permisos, confirmaciones y límites que el chat, cada una en su conversación «Rutina: <nombre>». Nunca aprueban nada solas: si una acción pide confirmación con la ventana oculta, Windows muestra «Farrx necesita tu confirmación: <acción>» y la petición queda esperando en la ventana; si no respondes en 5 minutos se rechaza.
- Un comprobador (cada 30 s) pone en cola las rutinas vencidas; si hay una tarea en marcha esperan su turno (sin duplicados). *Detener* también detiene las rutinas y vacía la cola.
- **Hora local** del PC. Si Farrx estaba apagado o el PC en reposo y la hora ya pasó (más de 2 minutos), esa ejecución se marca **«Perdida»** en el historial y no se ejecuta después; se programa la siguiente. Cambio de hora (verano/invierno): una hora que no existe se salta (esa ejecución queda «Perdida») y una hora repetida se ejecuta una sola vez.
- **Iniciar con Windows (minimizado)** (Configuración, activado por defecto): Farrx arranca oculto en la bandeja (`--minimized`) para que las rutinas funcionen con la ventana cerrada. Se puede desactivar. Las compilaciones de desarrollo no tocan el inicio de Windows al arrancar.

**Memoria** (pantalla *Memoria*): preferencias locales (máx. 500 caracteres cada una, hasta 200) que ves, editas y borras. Se guardan solo en este PC, pero **cada tarea las envía a la IA** como «Preferencias del usuario»; son preferencias, no órdenes: nunca anulan las reglas de seguridad. El asistente puede guardarlas (`memory_save`, «Recordar: <texto>») y olvidarlas (`memory_forget`), siempre con confirmación si la tarea leyó contenido externo. **Se rechazan** contraseñas, claves de API, tokens y números de tarjeta o de cuenta (también en rutinas), tanto desde la pantalla como desde el asistente.

## Voz (Fase 4)

Dictado en español con **Whisper base** (cuantizado, ≈76 MB) que corre **en tu PC** (Node + onnxruntime, solo CPU). El audio **nunca sale del PC** y no se guarda: se graba en memoria, se transcribe y se descarta.
- **Consentimiento**: la primera vez que pulsas el micrófono (🎤 junto a la caja de mensaje, o el atajo) Farrx pregunta antes de descargar el modelo: «Para dictar, Farrx descarga un modelo de voz (≈76 MB) desde Hugging Face. El audio se procesa solo en tu PC y nunca se envía a internet.» con *Descargar* / *Cancelar*. Se ve una barra de progreso y puedes cancelar (se borran los restos). La descarga es el único acceso a internet de la voz (archivos del modelo, versión fija y SHA-256 por archivo) y queda en *Actividad → Acciones* como «Descarga del modelo de voz» con tamaño y URL. También puedes descargarlo o **borrarlo** en *Configuración → Voz*.
- **Uso**: pulsa 🎤 (o `Control+Alt+V`, que muestra la ventana y alterna grabar/parar). Hay un cronómetro visible y un máximo de **60 s** (se detiene solo). Aparece «Transcribiendo…» y el texto va a la caja de mensaje **para que lo revises**; no se envía hasta que pulses *Enviar*. Si activas *Enviar automáticamente lo dictado* (Configuración → Voz, **desactivado por defecto**) se envía de inmediato.
- **Privacidad (S11)**: la voz nunca contacta a la IA. El texto dictado solo sale hacia la API cuando tú envías el mensaje, y entonces aparece en *Datos enviados* como cualquier mensaje.
- **Detener** (botón, atajo o cerrar la ventana) cancela una transcripción en curso y mata el proceso de voz.
- **Micrófono**: WebView2 solo concede el permiso de micrófono a la página de la propia app (`tauri.localhost`; en desarrollo también el servidor local); cualquier otro permiso (cámara, ubicación, notificaciones web, portapapeles…) y el micrófono para otras páginas se **deniegan** (`on_permission_request` en `src-tauri/src/lib.rs`). La CSP no cambia: la grabación usa Web Audio (`ScriptProcessor`), sin scripts `blob:`. Si Windows tiene el micrófono bloqueado, activa *Configuración › Privacidad › Micrófono › Permitir que las aplicaciones de escritorio accedan al micrófono*.
- **Requisitos**: en la app instalada, Node y el script van dentro del instalador (ver *Instalador*). En desarrollo hace falta Node (`FARRX_NODE`, si no `node` del PATH) y `npm --prefix voice install`; el script se busca en los recursos de la app, luego en `FARRX_VOICE_WORKER` y, en desarrollo, en `voice/whisper.mjs`. El modelo vive en `%APPDATA%\com.farrx.app\voice-models`.

## Instalador

El instalador (NSIS, español, **por usuario: no pide administrador**) incluye todo lo que Farrx necesita: `node.exe` (copia del Node 24 instalado en tu PC al compilar; no está en el repositorio), el sidecar del navegador (`playwright-core` solo; usa tu Edge, no descarga navegadores) y el worker de voz con sus dependencias reducidas a win32-x64. Crea un acceso en el menú Inicio. No necesita Node, Rust ni internet para funcionar (la voz y las actualizaciones usan internet solo cuando tú lo pides).

**Compilarlo** (Windows, con los requisitos de arriba y `npm install`, `npm --prefix sidecar install`, `npm --prefix voice install`):

```powershell
npm run app:build
```

1. `scripts/prepare-resources.ps1` (idempotente) arma `src-tauri/target/resources-staging/`: `node/` (≈88 MB), `sidecar/` (≈16 MB), `voice/` (≈97 MB).
2. `tauri build` genera `src-tauri/target/release/bundle/nsis/Farrx_<versión>_x64-setup.exe` (≈58 MB comprimido; ≈218 MB instalado).

Esta compilación local **no** necesita clave de firma de actualizaciones ni genera paquete de actualización (eso es `npm run app:release`, abajo). La primera compilación tarda ~15 min (LTO) y necesita varios GB libres en `C:`.

**Dónde busca Farrx cada pieza** (app instalada): primero la carpeta de recursos (`node\node.exe`, `sidecar\dist\index.js`, `voice\whisper.mjs`); después `FARRX_NODE`, `FARRX_SIDECAR`, `FARRX_VOICE_WORKER`; solo en desarrollo, `node` del PATH y las carpetas del repositorio. La app instalada **nunca** usa el `node` del PATH.

**SmartScreen**: por ahora el instalador **no está firmado** con certificado de código. Windows mostrará «Windows protegió su PC»: pulsa *Más información → Ejecutar de todos modos*. Más adelante puedes comprar un certificado OV y firmar: define la variable de entorno `FARRX_SIGN_COMMAND` antes de compilar (por ejemplo `signtool sign /sha1 <huella> /fd sha256 /tr http://timestamp.digicert.com /td sha256 %1`); se pasa a `bundle.windows.signCommand`. Vacía = sin firmar. (Con OV la reputación de SmartScreen se gana con el tiempo; EV la da al instante.)

**Prueba rápida del instalador**: cierra Farrx y ejecuta `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/smoke-install.ps1` (instala en silencio en una carpeta temporal, abre con `--minimized`, comprueba el proceso, lo cierra y desinstala).

**Licencias**: el instalador redistribuye Node.js (licencia MIT; su `LICENSE` va junto a `node.exe`), Playwright (Apache-2.0), onnxruntime (MIT) y `@huggingface/transformers` (Apache-2.0); el modelo Whisper se descarga aparte por el usuario.

## Actualizaciones

Farrx se actualiza desde las **Releases de GitHub** del repositorio público del código. Las actualizaciones van **firmadas** con una clave tuya protegida con contraseña; la app solo instala paquetes que verifica con la clave pública que lleva dentro. Al iniciar (si lo dejas activado) busca y **solo avisa**; instalar siempre requiere tu confirmación en *Configuración → Actualizaciones* (*Buscar actualizaciones* → *Instalar versión X* → *Confirmar e instalar*). Sin conexión, sin versión publicada o sin configurar, muestra un aviso en español y no pasa nada más.

**Configuración única**

1. Pon tu repositorio en `src-tauri/tauri.conf.json` → `plugins.updater.endpoints` (hoy `https://github.com/OWNER/REPO/releases/latest/download/latest.json`; **cambia `OWNER/REPO`**; mientras tenga el marcador, la app dice «no configuradas»).
2. Genera el par de claves **con contraseña** (una vez):
   ```powershell
   npx tauri signer generate -w $env:USERPROFILE\.tauri\farrx-updater.key
   ```
3. Copia el contenido del archivo `.pub` generado a `src-tauri/updater.pub` (es la clave **pública**; se sube al repositorio). `scripts/build-app.ps1` la pasa a la compilación.

> ⚠ **Haz copia de seguridad de la clave privada y de su contraseña.** Si las pierdes, las apps ya instaladas **no podrán actualizarse** (no aceptarán paquetes firmados con otra clave) y tendrás que reinstalar a mano. Nunca subas la clave privada al repositorio.

**Publicar una versión**

1. Sube la versión en `package.json` (`tauri.conf.json` la sigue). El script no la cambia.
2. `npm run app:release -- -Repo OWNER/REPO -Notes "Qué cambió"` (pide la contraseña, o usa `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`). Falla con un mensaje claro si falta `updater.pub` o la clave privada.
3. Genera en `src-tauri/target/release/bundle/nsis/`: el instalador, su `.sig` y `latest.json` (`version`, `notes`, `pub_date`, `platforms.windows-x86_64.{signature,url}`), e imprime el comando `gh release create vX.Y.Z …` exacto. **Ejecútalo tú**: el script no publica nada.

Opcional: `.github/workflows/release.yml` hace lo mismo en GitHub (Actions → Release → *Run workflow*) con dos *Actions secrets*, `TAURI_SIGNING_PRIVATE_KEY` y `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; no se ejecuta solo y no está probado.

La instalación de la actualización es «pasiva» (barra de progreso de Windows) y reinicia Farrx; no pide administrador (instalación por usuario).

## Seguridad

| Nivel | Ejemplos | Qué pasa |
|---|---|---|
| Lectura | leer, listar, buscar, listar apps | Automático **solo** dentro de carpetas/dominios permitidos |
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

## Limitaciones conocidas

- **La lista de comandos bloqueados es una defensa adicional, no una garantía.** `shell_run` pide confirmación siempre; el bloqueo (formatear, `diskpart`, borrar la raíz de una unidad, `Invoke-Expression`, comandos codificados en Base64, apagado…) normaliza el texto y sobrebloquea a propósito, pero no puede ver construcciones armadas en tiempo de ejecución (`$a+$b`, operador `-f`). Lo que protege es la confirmación que ves.
- **Un lote de movimientos detenido puede quedar a medias.** Si pulsás *Detener* durante `fs_move_batch`, lo ya movido no se deshace: el chat informa exactamente qué elementos se movieron y cuáles no, y se retiran las carpetas vacías que el propio lote creó.
- **Borrar una carpeta autorizada en sí misma** se rechaza *después* de la confirmación (el aviso llega tarde). Es un detalle de usabilidad conocido; la carpeta nunca se borra.
- **La clasificación de envío y de compra es heurística.** Se basa en palabras, estructura del formulario y dominios; puede fallar en ambos sentidos. Lo que protege es la confirmación que ves y los dominios permitidos.
- **El filtro de texto oculto de las páginas es de mejor esfuerzo** (ver Limitaciones del navegador): no es una garantía.
- Las apps se abren solo desde carpetas del sistema, el registro (*App Paths*) o rutas completas de la lista permitida; nunca se busca en `PATH` ni en la carpeta actual.

## Configuración

| Opción | Por defecto | Dónde |
|---|---|---|
| Modelo | `claude-sonnet-5-6` (también `claude-opus-5-6`, `claude-haiku-5-5`, `claude-fable-5-2`) | Configuración |
| Máximo de pasos por tarea | 40 | Configuración |
| Gasto máximo por tarea | US$ 1 | Configuración |
| Modificar | Confirmar | Permisos |
| Bloqueados siempre (compras, pagos, banca) | vacío; se suma a la lista integrada, que no se puede quitar | Permisos |
| Tema | Sistema | Configuración |
| Atajos | `Control+Alt+Space` (mostrar), `Control+Alt+X` (detener) | Configuración |
| Iniciar con Windows (minimizado) | Activado | Configuración |
| Buscar actualizaciones al iniciar | Activado (solo avisa) | Configuración → Actualizaciones |
| Atajo de voz | `Control+Alt+V` | Configuración → Voz |
| Enviar automáticamente lo dictado | Desactivado | Configuración → Voz |

Los datos viven en `%APPDATA%\com.farrx.app` (base SQLite y clave cifrada).

## Funciones pendientes (no simuladas)

| Función | Fase |
|---|---|
| Archivos, apps, comandos, portapapeles, notificaciones | 2 — hecha |
| Navegador (Edge, perfil dedicado), Gmail, Drive, Asana, WhatsApp (solo lectura), conectores MCP/API | 3 — hecha, pendiente de tu aprobación |
| Rutinas programadas, memoria editable | 4 — hecha, pendiente de tu aprobación |
| Voz local (Whisper) | 4 — hecha, pendiente de tu aprobación |
| Control visual (UI Automation, capturas, ratón/teclado) | 5 |
| Instalador (NSIS, sin firmar) y actualizaciones firmadas | 5 — hecho, pendiente de tu aprobación |
