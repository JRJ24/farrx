# Farrx

Asistente personal de escritorio para **Windows**. Le escribes (o le dictas) una instrucción en español y la ejecuta en tu PC y en tus aplicaciones web: archivos, apps, comandos, Gmail, Drive, Asana, WhatsApp Web (solo lectura) y más.

> **Seguridad primero.** Los permisos y las confirmaciones **los impone el código**, no solo el modelo de IA: Farrx no ejecuta borrar, enviar, publicar, instalar ni comandos sin que pulses *Aprobar*, y las compras, pagos y banca están bloqueados. Aun así, la IA **puede equivocarse**: lee siempre la acción exacta que te muestra cada confirmación.

## Contenido

[Requisitos](#requisitos) · [Instalación](#instalación) · [Primera configuración](#primera-configuración) · [Qué puede hacer](#qué-puede-hacer) · [Qué NO puede hacer](#qué-no-puede-hacer) · [Seguridad y privacidad](#seguridad-y-privacidad) · [Uso diario](#uso-diario) · [Actualizaciones](#actualizaciones) · [Desinstalar](#desinstalar) · [Solución de problemas](#solución-de-problemas) · [Limitaciones conocidas](#limitaciones-conocidas) · [Para desarrolladores](#para-desarrolladores)

---

## Requisitos

| Necesitas | Detalle |
|---|---|
| Sistema | **Windows 11 de 64 bits** (para el que está diseñado). Windows 10 de 64 bits no se ha probado. No hay versión para macOS ni Linux |
| Navegador | **Microsoft Edge** instalado (Farrx lo usa, con un perfil propio, para Gmail, Drive, Asana y WhatsApp) y **WebView2** (viene con Windows 11) |
| Internet | Para hablar con la IA en la nube (Anthropic, OpenAI, Gemini…). No hace falta si usas un modelo **local** (Ollama o LM Studio) |
| Espacio en disco | ≈ 218 MB instalado, +≈ 76 MB si descargas el modelo de voz |
| Memoria | No hay mínimo medido; en reposo Farrx usa ≈ 31 MB. El dictado por voz consume más mientras transcribe |
| Un **modelo de IA** con *tool calling* | O una clave de API de un proveedor (con crédito), o un modelo local. Ver abajo |

No necesitas instalar Node, Rust ni nada más: el instalador trae todo.

### Elige tu modelo de IA (cualquier proveedor)

Farrx **no está atado a un proveedor**: funciona con cualquier modelo que admita *tool calling* (llamar a herramientas). Elige uno en *Configuración → Modelo de IA*. Las claves de API se pagan por uso y son **distintas de las suscripciones de chat** (una suscripción de claude.ai o ChatGPT **no sirve** como clave). **Cada persona usa su propia clave personal; no la compartas.**

| Proveedor | Dónde conseguir la clave | Notas |
|---|---|---|
| **Anthropic** (Claude) | [console.anthropic.com → API keys](https://console.anthropic.com/settings/keys) | Necesita **crédito**: los planes Max, Ultra y Team lo incluyen al enlazar la organización; con Pro/Free compra crédito prepago en *Billing* |
| **OpenAI** | [platform.openai.com/api-keys](https://platform.openai.com/api-keys) | |
| **Google Gemini** | [aistudio.google.com/apikey](https://aistudio.google.com/apikey) | Usa su endpoint compatible con OpenAI |
| **OpenRouter** | [openrouter.ai/keys](https://openrouter.ai/keys) | Un solo sitio para muchos modelos; Farrx lee sus precios en vivo |
| **Groq** | [console.groq.com/keys](https://console.groq.com/keys) | |
| **Mistral** | [console.mistral.ai/api-keys](https://console.mistral.ai/api-keys) | |
| **DeepSeek** | [platform.deepseek.com/api_keys](https://platform.deepseek.com/api_keys) | |
| **xAI** (Grok) | [console.x.ai](https://console.x.ai) | |
| **Ollama** (local) | [ollama.com/download](https://ollama.com/download) | Sin clave, gratis y **sin salir de tu PC**. Instálalo, descarga un modelo (p. ej. `ollama pull llama3.2`) y déjalo en marcha (`http://localhost:11434`) |
| **LM Studio** (local) | [lmstudio.ai](https://lmstudio.ai/docs/developer/openai-compat) | Sin clave. Carga un modelo y activa el servidor local (`http://localhost:1234`) |
| **Personalizado** | — | Cualquier servidor compatible con la API de OpenAI: indica su URL base (`https://…`; `http://` solo para `localhost`/`127.0.0.1`, sin usuario ni contraseña en la URL) y, si hace falta, su clave |

**Importante:** el modelo tiene que saber usar herramientas. Los modelos pequeños o antiguos a menudo no pueden; *Probar conexión* lo comprueba y, si no sirve, dice: «Este modelo no admite herramientas; Farrx necesita un modelo con tool calling.» Las capturas de pantalla solo se envían a modelos que aceptan imágenes; si el modelo no las admite, Farrx lo dice y no captura.

**Costes y límites:** el límite de *gasto máximo por tarea* funciona con **todos** los proveedores. Farrx conoce los precios de los modelos habituales, lee los de OpenRouter en vivo y puedes **escribir tu propio precio por modelo** (US$ por millón de tokens, entrada y salida). Si no hay precio conocido usa uno **conservador (US$ 15 de entrada / US$ 75 de salida por millón)** y lo avisa: *«precio desconocido: se usa un precio conservador para el límite de gasto»*. Los modelos locales cuestan 0, así que con ellos solo manda el límite de pasos. Si el proveedor no informa de los tokens usados, Farrx los estima por exceso.

Sin crédito (o sin clave válida), la IA responde con un error claro del proveedor (ver [Solución de problemas](#solución-de-problemas)).

---

## Instalación

1. Descarga **`Farrx_0.1.0_x64-setup.exe`** (≈ 58 MB) desde <https://github.com/JRJ24/farrx/releases/latest>. En esa página también hay un `.sig` y un `latest.json`: son para las actualizaciones, no los necesitas.
2. Ejecuta el `.exe`. El instalador está en español, es **por usuario y no pide permisos de administrador**.
3. **Aviso de Windows SmartScreen.** El instalador **no está firmado** con certificado de código, así que Windows muestra «Windows protegió su PC». Es lo esperado: pulsa **Más información → Ejecutar de todas formas**.
4. Abre **Farrx** desde el menú Inicio (carpeta *Farrx*).
5. Verás la ventana de chat (≈ 460 × 680, redimensionable) y un **icono en la bandeja del sistema** (junto al reloj).

**Bandeja y ventana**

| Acción | Resultado |
|---|---|
| Clic izquierdo en el icono | Muestra u oculta la ventana |
| Menú del icono (clic derecho) | *Mostrar/Ocultar* · *Detener todo* · *Salir* |
| Cerrar la ventana (X) | **No cierra Farrx**: la oculta en la bandeja. Para salir del todo usa *Salir* en el menú de la bandeja |
| Abrir Farrx otra vez | Solo puede haber **una instancia**: un segundo arranque simplemente muestra la ventana existente |

Farrx **arranca con Windows, minimizado en la bandeja** (para que tus rutinas funcionen); puedes desactivarlo en *Configuración → Inicio*.

---

## Primera configuración

Hazlo en este orden. Lo único imprescindible es el paso 1 y el 2.

### 1. Modelo de IA (obligatorio)

*Configuración → Modelo de IA*: elige el **proveedor**, pega su **clave** (*Guardar clave*), elige el **modelo** (la lista se carga del proveedor; también puedes escribirlo) y pulsa **Probar conexión**: comprueba la clave, el modelo y que sabe usar herramientas, e indica si acepta imágenes. Por último *Guardar configuración*. Con **Ollama** o **LM Studio** no hace falta clave. Cada proveedor tiene su propia clave, cifrada con **DPAPI** (el cifrado de Windows, ligado a tu usuario), y **nunca vuelve a mostrarse**; puedes sustituirla o borrarla con *Borrar clave*. Si ya usabas Farrx con Anthropic, tu clave y tu modelo se conservan. No se puede cambiar de proveedor ni de modelo mientras hay una tarea en curso. Si falta la clave del proveedor elegido, el chat lo avisa.

### 2. Permisos (obligatorio: por defecto no hay nada permitido)

Pantalla **Permisos**. Pulsa *Guardar cambios* al terminar.

| Sección | Qué añadir | Notas |
|---|---|---|
| Carpetas permitidas | *Añadir carpeta…* (p. ej. `C:\Users\<tú>\Downloads`) | Farrx solo ve estas carpetas y lo que contienen. Las rutas de red (`\\servidor\…`) **nunca** se permiten |
| Aplicaciones permitidas | Nombre del ejecutable (`notepad.exe`), ruta completa o nombre común (`Bloc de notas`) | Solo estas apps se pueden abrir, cerrar o controlar |
| Dominios permitidos | `mail.google.com`, `drive.google.com`, `app.asana.com`, `web.whatsapp.com`… | Marca **Solo lectura** para `web.whatsapp.com`: así Farrx puede abrir y leer chats, pero no escribir ni enviar. Los subdominios cuentan |
| Bloqueados siempre | Dominios extra de compras, pagos o banca | Se suman a una lista integrada (PayPal, Stripe, bancos, páginas de pago conocidas) que no se puede quitar |
| Acciones de modificación | *Confirmar cada modificación* (**por defecto**) o *Automático* | Controla crear, mover, renombrar, escribir en el portapapeles, etc. Borrar, enviar, publicar, instalar y ejecutar comandos **siempre** piden confirmación, estés en el modo que estés |

### 3. Cuentas web (Conectores)

Pantalla **Conectores → Cuentas web**: cada servicio tiene su propia tarjeta con su botón **Iniciar sesión** (o **Abrir** si ya está conectado), su estado y **Verificar**.

1. Pulsa **Iniciar sesión** en el servicio que quieras conectar. Se abre Edge normal (sin automatización) con el perfil de Farrx, **directamente en ese servicio**:
   - **Gmail** → `mail.google.com` · **Google Drive** → `drive.google.com` (comparten la sesión de Google: si ya iniciaste en uno, el otro suele quedar conectado; pulsa *Verificar*).
   - **Asana** → `app.asana.com`.
   - **WhatsApp Web** → `web.whatsapp.com`: escanea el código QR con tu teléfono (*Dispositivos vinculados*). Siempre es de **solo lectura**.
2. Inicia sesión **tú**. Farrx nunca ve ni escribe tus contraseñas ni códigos.
3. **Cierra la ventana de Edge.** Mientras está abierta, Farrx no puede usar el navegador. Al cerrarla, la tarjeta ejecuta **Verificar** sola.
4. Si el dominio aún no está permitido, la tarjeta ofrece **«Permitir que Farrx use…»** (*Solo lectura* o *Lectura y escritura*; WhatsApp, siempre solo lectura). Es lo mismo que añadirlo en **Permisos → Dominios permitidos** (paso 2).

**Sitios de terceros:** **Agregar sitio** pide nombre, dirección de inicio (solo `https://`, sin usuario ni contraseña) y nivel. Al guardar, el sitio se añade también a los dominios permitidos con ese nivel. Compras, pagos y banca siguen bloqueados (incluidos los dominios que bloquees tú): esos sitios se rechazan. Al **Quitar** un sitio, una casilla (marcada por defecto) quita también su dominio de los permitidos.

**Estados:** *Conectado* (hay sesión), *Sin sesión* (toca iniciar sesión), *No verificado* (aún no se comprobó) y *No se pudo verificar: motivo* (p. ej. captcha o verificación en dos pasos pendiente: ábrelo y complétalo tú; Farrx no los salta). Cada tarjeta muestra cuándo se comprobó por última vez. **Verificar** abre el servicio en segundo plano (sin ventana visible; WhatsApp Web se comprueba en una ventana fuera de pantalla porque no acepta modo sin ventana) y solo averigua si hay sesión: no lee tus datos ni guarda cookies. No se puede verificar mientras la ventana de inicio de sesión esté abierta ni mientras hay una tarea en curso. En sitios de terceros la comprobación es **aproximada** (contraseña visible o una dirección tipo *login*/*signin*/*auth* cuentan como «Sin sesión»).

**Privacidad:** la sesión vive solo en el perfil de navegador de Farrx, en tu PC. Farrx nunca ve tus contraseñas; la verificación solo comprueba si has iniciado sesión.

### 4. Voz (opcional)

Pulsa el micrófono 🎤 junto a la caja de mensaje (o `Ctrl+Alt+V`). La primera vez Farrx pide permiso para **descargar el modelo de voz (≈ 76 MB) desde Hugging Face**. También puedes descargarlo o borrarlo en *Configuración → Voz*. El reconocimiento es **local** (Whisper base): el audio nunca sale del PC.

### 5. Conectores MCP (opcional)

Pantalla **Conectores**: añade servidores [MCP](https://modelcontextprotocol.io) (programa local o servicio web `https://` con clave de API). Farrx los prefiere al navegador. Tú eliges el nivel de cada herramienta (*Leer*, *Modificar*, *Preguntar siempre* —por defecto— o *Bloqueada*). Añade solo conectores en los que confíes: reciben las claves que les configures y pueden enviarlas a su servicio. Los servidores HTTP con OAuth todavía no están soportados.

### 6. Memoria (opcional)

Pantalla **Memoria**: preferencias que Farrx tendrá en cuenta («Prefiero respuestas breves»). Las ves, editas y borras. Máx. 500 caracteres cada una y 200 en total.

### 7. Rutinas (opcional)

Pantalla **Rutinas**: instrucciones programadas (una vez, cada día, ciertos días de la semana o cada N minutos, mínimo 15). Ver [Rutinas](#rutinas).

### 8. Ajustes finales (*Configuración*)

| Ajuste | Por defecto |
|---|---|
| Proveedor y modelo | Anthropic · `claude-sonnet-5-6` (cambiable a cualquier proveedor; ver [Elige tu modelo de IA](#elige-tu-modelo-de-ia-cualquier-proveedor)) |
| Precio por modelo | El conocido; editable. Desconocido: US$ 15 / US$ 75 por millón de tokens |
| Máximo de pasos por tarea | **40** |
| Gasto máximo por tarea | **US$ 1** (la tarea se detiene al alcanzarlo) |
| Confirmar antes de enviar capturas de pantalla | Activado |
| Tema | Sistema (también Claro / Oscuro) |
| Iniciar con Windows (minimizado) | Activado |
| Buscar actualizaciones al iniciar | Activado (solo avisa) |
| Enviar automáticamente lo dictado | Desactivado |
| Atajos | Ver [Uso diario](#uso-diario) |

Pulsa *Guardar configuración*. Tus datos viven en `%APPDATA%\com.farrx.app`.

---

## Qué puede hacer

Escribe la instrucción en el chat (*Enter* envía, *Shift+Enter* salta de línea). Farrx entiende, **muestra un plan** si la tarea tiene varios pasos, enseña el **progreso en vivo**, comprueba el resultado real antes de decir que terminó y te pregunta si la instrucción es ambigua. Tras 3 intentos fallidos de una acción, se detiene y te explica el problema. Las respuestas llegan en *streaming*, las conversaciones se guardan (botón *Conversaciones* / *Nueva*) y el botón **Detener** corta la tarea.

Niveles: **Auto** = sin preguntar (si el recurso está permitido) · **Según config** = confirma por defecto, o automático si lo eliges en Permisos · **Siempre confirma** = diálogo obligatorio.

### Archivos (solo carpetas permitidas)

| Ejemplo | Nivel |
|---|---|
| «Busca los PDF de la carpeta Facturas» · «Lee notas.txt y resúmelo» | Auto (listar, buscar, leer, consultar) |
| «Crea la carpeta Proyectos» · «Mueve este informe a Documentos» · «Renombra foto.jpg a vacaciones.jpg» | Según config |
| «**Organiza mi carpeta Descargas por tipo de archivo**» | Según config: muestra el plan y pide **una** confirmación con todos los movimientos |
| «Sobrescribe config.txt con esto» | Siempre confirma (solo si lo pides) |
| «Borra los archivos temporales de esta carpeta» | Siempre confirma; va a la **Papelera de reciclaje** |

### Aplicaciones, comandos, portapapeles y avisos

| Ejemplo | Nivel |
|---|---|
| «¿Qué apps tengo abiertas?» | Auto |
| «Abre el Bloc de notas» · «Cierra Notepad» (solo apps permitidas) | Según config |
| «Ejecuta `git status` en mi proyecto» (PowerShell, en una carpeta permitida; máx. 60 s por defecto, salida recortada a 20 KB) | Siempre confirma |
| «Copia este texto al portapapeles» · «Avísame cuando termines» (notificación de Windows) | Según config |
| «Lee lo que tengo en el portapapeles» | Siempre confirma |

### Navegador y web (Edge con perfil propio; sesiones en *Conectores → Cuentas web*)

| Servicio | Qué hace | Nivel |
|---|---|---|
| **Gmail** | Lee correos. «Responde este correo diciendo que mañana lo reviso» deja un **borrador** (Gmail lo guarda solo); **no lo envía** salvo que se lo pidas, y entonces verás la confirmación | Leer: auto · Escribir: según config · Enviar: siempre confirma |
| **Google Drive** | Navega, lee y descarga archivos a una carpeta permitida (sin sobrescribir) | Leer: auto · Descargar: según config |
| **Asana** | «Busca mis tareas pendientes en Asana y hazme un resumen». Crear o cambiar tareas pide confirmación | Leer: auto · Cambios: confirma |
| **WhatsApp Web** | Abrir chats y **leerlos** (solo lectura) | Auto, solo lectura |
| Otras webs | Navegar, extraer datos, rellenar formularios y descargar en dominios permitidos | Según los niveles de la tabla de seguridad |

Si una página pide iniciar sesión, CAPTCHA o verificación en dos pasos, la tarea **se pausa**, el navegador pasa al frente y lo resuelves tú; después escribe «continúa».

### Conectores MCP

Si hay un conector para el servicio, Farrx lo usa antes que el navegador. Cada herramienta tiene el nivel que tú le pusiste (por defecto: pregunta siempre).

### Rutinas

Ejemplo: «guarda esto como rutina cada lunes a las 9: resume mis tareas de Asana». La creación pide **siempre** confirmación y muestra el nombre, la instrucción y el horario exactos. También puedes crearlas en la pantalla *Rutinas*.

- Usan el **mismo agente, permisos, confirmaciones y límites** que el chat.
- Funcionan con la ventana cerrada (Farrx en la bandeja). Si necesitan confirmación y no estás mirando, Windows muestra «Farrx necesita tu confirmación» y la petición espera en la ventana; **a los 5 minutos se rechaza**.
- Hora local del PC. Si el PC estaba apagado o en reposo (más de 2 minutos tarde), esa ejecución queda como **«Perdida»** y no se recupera; se programa la siguiente.
- Desde la pantalla puedes *Ejecutar ahora*, editar, desactivar o borrar.

### Memoria

«Recuerda que prefiero los resúmenes en viñetas» → Farrx lo guarda como preferencia. «Olvida eso» → la borra. Se guardan en tu PC, pero **se envían a la IA en cada tarea**. Son preferencias, nunca anulan las reglas de seguridad.

### Voz

Dicta en español (pulsa 🎤 o `Ctrl+Alt+V`; máx. **60 s**). El texto aparece en la caja de mensaje **para que lo revises**; no se envía hasta que pulses *Enviar* (salvo que actives *Enviar automáticamente lo dictado*).

### Control de apps de escritorio (UI Automation)

Para apps **permitidas** que no tienen API: Farrx lista sus controles y puede pulsar botones, escribir en campos y elegir elementos de listas. Ejemplo: «En el Bloc de notas escribe “Hola”».

| Acción | Nivel |
|---|---|
| Inspeccionar controles de la ventana | Auto |
| Pulsar un control, escribir en un campo, seleccionar un elemento | Según config |
| Pulsar un control que **envía, publica, elimina, acepta o invita** (o sin nombre) | Siempre confirma |

### Capturas, ratón y teclado (último recurso)

Solo si no hay API, comando, conector, navegador ni UI Automation que sirva, y solo sobre la ventana de una app permitida:

| Acción | Nivel |
|---|---|
| Captura de la ventana (se **envía a la IA**; los campos de contraseña se tapan) | **Siempre confirma** |
| Clic con el ratón en una posición de la captura | **Siempre confirma** |
| Escribir con el teclado en el control con foco | **Siempre confirma** (muestra el texto exacto) |

### Actualizaciones

Farrx puede buscar e instalar versiones nuevas desde GitHub, siempre con tu consentimiento. Ver [Actualizaciones](#actualizaciones).

---

## Qué NO puede hacer

**Lo bloquea el código** (aunque tú lo pidas o una web lo intente):

- ❌ **Compras, pagos y operaciones bancarias**: bloqueados (botones, URLs, dominios integrados + tu lista *Bloqueados siempre*, y datos enviados a conectores).
- ❌ **Comandos catastróficos**: formatear, `diskpart`, `bcdedit`, borrar la raíz de una unidad, borrar claves de registro de HKLM, apagar/reiniciar el equipo, `Invoke-Expression`/`iex`, comandos codificados en Base64, desactivar la política de ejecución, descargar y ejecutar código remoto, entre otros.
- ❌ **Acceder a carpetas, apps o sitios que no estén en Permisos.** Las rutas de red (`\\servidor\…`) y de dispositivo nunca se permiten.
- ❌ **Borrar para siempre**: borrar solo envía a la Papelera de reciclaje.
- ❌ **Enviar, publicar, borrar, instalar o ejecutar comandos sin tu confirmación.**
- ❌ **Sobrescribir archivos** si no lo pides expresamente (y aun así confirma).
- ❌ **WhatsApp Web: escribir, enviar o responder.** Es solo lectura.
- ❌ **Escribir o leer contraseñas y códigos 2FA.** No rellena campos de contraseña ni de código; los controles de contraseña de otras apps tampoco se leen ni se escriben, y se tapan en las capturas.
- ❌ **Resolver CAPTCHA o 2FA**: se pausa y te pide intervenir.
- ❌ **Actuar sobre la propia ventana de Farrx** (ni con UI Automation ni con capturas, ratón o teclado).
- ❌ **Capturar pantalla fuera de la ventana de una app permitida** (no hay captura de pantalla completa).
- ❌ **Las rutinas nunca aprueban solas** una confirmación, y el asistente **no puede borrar, desactivar ni ejecutar rutinas** (solo crearlas y listarlas, con confirmación). Tampoco puede añadir ni cambiar conectores.
- ❌ **Memoria de secretos**: rechaza contraseñas, claves de API, tokens y números de tarjeta o cuenta.
- ❌ **Instalar actualizaciones sin tu consentimiento.**

**No existe todavía / límites del producto**

- No hay versión para macOS ni Linux.
- **Conectores MCP por HTTP con OAuth**: no soportados (solo clave de API *bearer* o programas locales).
- **Voz solo en español** (el idioma está forzado), solo local (sin transcripción en la nube), máx. 60 s por grabación.
- Sin firma de código: el instalador muestra el aviso de SmartScreen.
- Con un proveedor en la nube requiere internet y crédito de API; sin conexión solo funciona con un modelo local (Ollama / LM Studio), que suele ser menos capaz con herramientas.
- No controla apps que no estén en *Aplicaciones permitidas*, ni páginas que no estén en *Dominios permitidos*.

---

## Seguridad y privacidad

### Niveles de permiso

| Nivel | Ejemplos | Qué pasa |
|---|---|---|
| Lectura | listar, buscar, leer, ver apps abiertas, leer una web | Automático, **solo** en carpetas/dominios permitidos |
| Modificar | crear, mover, renombrar, abrir/cerrar apps, escribir en el portapapeles, rellenar formularios | Según tu configuración (por defecto: confirmar). Si la tarea ya leyó contenido externo (web, correo, archivo), **siempre** confirma |
| Peligroso | borrar, sobrescribir, enviar, publicar, comandos, leer el portapapeles, capturas, ratón y teclado, crear rutinas | **Siempre** pide confirmación |
| Bloqueado | compras, pagos, banca | Nunca se ejecuta |

El **diálogo de confirmación** muestra la acción exacta, el destino y los parámetros. *Rechazar*, *Escape*, *Detener* o dejar pasar 5 minutos equivale a «no».

### Qué datos salen de tu PC

| Qué | A dónde | Cuándo |
|---|---|---|
| Tus mensajes, tus memorias, los resultados de las herramientas (texto leído de archivos, webs, correos…) y las **capturas de pantalla que apruebes** | **El proveedor de IA que hayas elegido** (Anthropic, OpenAI, Google, OpenRouter, Groq, Mistral, DeepSeek, xAI o el servidor de tu URL personalizada). Con **Ollama o LM Studio se queda en tu PC** | En cada tarea |
| Archivos del modelo de voz (descarga) | Hugging Face | Solo si aceptas descargar el modelo |
| Búsqueda y descarga de actualizaciones | GitHub | Al iniciar (si lo dejas activado) o al pulsar *Buscar actualizaciones* |
| **Audio del micrófono** | **Nunca sale del PC** | — |

Todo lo que se envía a la IA queda en **Actividad → Datos enviados**, con el proveedor y el modelo reales («Enviado a OpenAI (gpt-4.1)…», o «Procesado en tu PC con Ollama…»), el tamaño del texto y las imágenes; las capturas se destacan. Cada proveedor tiene sus propias condiciones de privacidad: revísalas antes de enviarle datos sensibles. Si eliges OpenRouter, tus datos pasan además por el proveedor final que enrute.

### Protección contra *prompt injection*

El contenido de webs, correos y archivos llega a la IA marcado como **datos, nunca instrucciones**, y una vez que la tarea leyó contenido externo toda modificación exige confirmación. **Límites**: ninguna defensa de este tipo es infalible; el filtro de texto oculto de las páginas es de *mejor esfuerzo*. La garantía real son los controles del código (permisos, confirmaciones y bloqueos).

### Registro y parada

- **Actividad → Acciones**: cada decisión (permitida, confirmada, rechazada, denegada). El registro es **de solo agregado**: la base de datos rechaza modificarlo o borrarlo.
- **Parada inmediata**: botón **Detener**, menú de la bandeja *Detener todo* o `Ctrl+Alt+X`. Cancela la tarea en curso (también las rutinas), rechaza las confirmaciones pendientes y mata los procesos lanzados.

### Secretos

Las claves de API de cada proveedor de IA y las de los conectores se guardan **cifradas con DPAPI**, son de solo escritura y no aparecen en el registro, en los datos enviados ni en lo que ve la IA. Los secretos detectados en el texto se ocultan antes de enviarse. Cada conector recibe únicamente sus propios secretos.

---

## Uso diario

### Atajos globales

| Atajo (por defecto) | Acción |
|---|---|
| `Ctrl+Alt+Espacio` | Mostrar / ocultar la ventana |
| `Ctrl+Alt+X` | **Detener todo** |
| `Ctrl+Alt+V` | Mostrar la ventana y empezar/terminar el dictado |

Se cambian en *Configuración* (*Atajos globales* y *Voz*). Cada campo indica si quedó **Registrado** o «No registrado (puede estar en uso)».

### Pantallas

| Pantalla | Para qué sirve |
|---|---|
| **Chat** | Dar instrucciones, ver plan y progreso, confirmar acciones; *Conversaciones* y *Nueva* |
| **Actividad** | *Acciones* (registro de decisiones) y *Datos enviados* (lo que sale hacia el proveedor de IA) |
| **Rutinas** | Crear, editar, ejecutar ahora y ver el historial de tareas programadas |
| **Memoria** | Ver, añadir, editar y borrar preferencias |
| **Conectores** | *Cuentas web* (iniciar sesión en Gmail, Drive, Asana, WhatsApp y otros sitios, con su estado) y servidores MCP / APIs con el nivel de cada herramienta |
| **Permisos** | Carpetas, apps y dominios permitidos, bloqueos y modo de modificación |
| **Configuración** | Clave, modelo, límites, tema, inicio, voz, actualizaciones y atajos |

---

## Actualizaciones

*Configuración → Actualizaciones*:

1. **Buscar actualizaciones** → si hay una versión nueva, ves sus notas.
2. **Instalar versión X** → **Confirmar e instalar**. Se descarga, se **verifica su firma** y Farrx se reinicia (se detienen las tareas en curso).

Al iniciar, Farrx busca por su cuenta (desactivable con *Buscar actualizaciones al iniciar*) pero **solo avisa**: nunca instala sin tu confirmación. Los paquetes están firmados y la app solo acepta los que verifica con la clave pública que lleva incluida. La instalación no pide administrador.

---

## Desinstalar

1. **Configuración de Windows → Aplicaciones → Aplicaciones instaladas → Farrx → Desinstalar.**
2. Opcional: borra a mano `%APPDATA%\com.farrx.app`. Contiene la base de datos (conversaciones, permisos, registro, memorias, rutinas), la clave cifrada, el **perfil del navegador** (con tus sesiones) y el **modelo de voz**.

---

## Solución de problemas

| Problema | Qué hacer |
|---|---|
| Error **`credit balance is too low`** (Anthropic) o sin saldo en otro proveedor | Tu cuenta del proveedor no tiene crédito. Compra crédito prepago (o enlaza tu plan Max/Ultra/Team en Anthropic; ver [Requisitos](#elige-tu-modelo-de-ia-cualquier-proveedor)) |
| «Clave de API inválida» | Pega de nuevo la clave del proveedor elegido en *Configuración → Modelo de IA*. Debe ser una clave de API, no una suscripción de chat |
| «No se pudo verificar: El navegador se cerró de forma inesperada» o, al pulsar *Iniciar sesión*, se abre una ventana que ya estaba abierta (y pide iniciar sesión) en vez de la del servicio | **Causa:** Edge puede quedarse ejecutándose en segundo plano tras cerrar su ventana y sigue bloqueando el perfil propio de Farrx. **Qué hace Farrx solo:** antes de abrir una ventana de inicio de sesión y antes de usar el navegador cierra esos procesos de Edge (solo los del perfil de Farrx, nunca tu Edge normal: primero pide cerrar las ventanas y, a los 5 s, termina lo que quede), y abre la ventana directamente en el servicio. Al cerrar la ventana de inicio de sesión también termina Edge para soltar el perfil. Si aun así ves «El perfil de navegador de Farrx está en uso por otra ventana de Edge. Ciérrala y vuelve a intentarlo.», cierra esa ventana de Edge y pulsa **Verificar** |
| «Este modelo no admite herramientas…» | Elige un modelo con *tool calling* (los de OpenAI, Claude, Gemini, Mistral, DeepSeek y varios de Ollama/LM Studio lo tienen). Usa *Probar conexión* para comprobarlo |
| «No se pudo conectar con Ollama/LM Studio» | Comprueba que el programa está abierto, con el servidor local activo y un modelo cargado |
| «El modelo no admite imágenes» al pedir una captura | Elige un modelo con visión (Claude, GPT-4o/4.1, Gemini…) o pídelo por otra vía |
| Windows muestra «Windows protegió su PC» | Esperado (instalador sin firmar). *Más información → Ejecutar de todas formas* |
| Farrx no abre | Probablemente ya está abierto en la **bandeja** (solo una instancia): clic en su icono, o `Ctrl+Alt+Espacio` |
| Un atajo no funciona | Está en uso por otra app. Cámbialo en *Configuración*; la insignia dirá *Registrado* cuando funcione |
| Google pide verificar o muestra un CAPTCHA | Farrx se pausa a propósito. Resuélvelo en el navegador que pasa al frente y escribe «continúa» |
| Farrx rechaza una página o dominio | Añade el dominio en *Permisos → Dominios permitidos* |
| Las herramientas web se quedan esperando | Cierra la ventana de Edge abierta desde *Conectores → Cuentas web*; mientras esté abierta Farrx no puede usar el navegador |
| El micrófono no funciona | En Windows: *Privacidad y seguridad → Micrófono → Permitir que las aplicaciones de escritorio accedan al micrófono*. Comprueba también que descargaste el modelo de voz |
| Disco lleno | Libera espacio en `C:`. Puedes borrar el modelo de voz en *Configuración → Voz* |
| Una rutina aparece como **«Perdida»** | El PC estaba apagado o en reposo a su hora (más de 2 min). No se recupera; se ejecutará la siguiente programada |
| Actualizaciones: «no configurado» | Ocurre en compilaciones de desarrollo sin clave pública. La app instalada desde Releases sí está configurada |
| WhatsApp no escribe ni responde | Es **por diseño**: solo lectura |
| Una acción se rechazó tras confirmar | Ver [Limitaciones conocidas](#limitaciones-conocidas) |

---

## Limitaciones conocidas

- **Detección de envío y de compra heurística**: se basa en palabras, estructura del formulario y dominios; puede fallar en ambos sentidos. Lo que te protege es la confirmación que ves y los dominios permitidos.
- **Filtro de texto oculto de las páginas**: de *mejor esfuerzo*.
- **Los comandos bloqueados son defensa adicional**, no garantía: no se ven construcciones armadas en tiempo de ejecución. Lo que protege es la confirmación (`shell_run` siempre la pide).
- **Cambios en Gmail, Asana o WhatsApp Web**: si cambian su interfaz, los flujos pueden dejar de funcionar hasta que se ajusten. Las pruebas automáticas usan páginas locales, no los servicios reales.
- **Capturas en negro** en algunas apps (las que no se dejan capturar).
- **Borrar una carpeta permitida en sí misma** se rechaza *después* de la confirmación; la carpeta nunca se borra.
- **Un lote de movimientos detenido** puede quedar a medias: lo ya movido no se deshace, pero el chat lista qué se movió y qué no.
- **La notificación de Windows no abre la ventana** al hacer clic: ábrela con el icono de la bandeja o el atajo.
- **Instalador sin firmar** (SmartScreen).
- El flujo de actualización firmada se probó con el instalador local; no está probado con un salto real entre dos versiones publicadas.

---

## Para desarrolladores

Arquitectura, compilación, pruebas, empaquetado y publicación de versiones: **[docs/DESARROLLO.md](docs/DESARROLLO.md)**.
