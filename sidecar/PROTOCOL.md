# Farrx browser sidecar protocol (v1)

The Rust core spawns the sidecar **only while a task uses the web**:

```
node sidecar/dist/index.js --profile <dir> --downloads <dir>
```

- `--profile`: dedicated Edge user-data dir (`%APPDATA%\com.farrx.app\browser-profile`). The user signs in there manually once; cookies persist.
- `--downloads`: temporary folder for downloads; the Rust core moves files to the allowed destination.

The sidecar **decides nothing about permissions**. The Rust core checks policy (allowlist, levels, purchase guard, confirmation) **before** sending any request. The sidecar still enforces these hard limits:

- only `http:`/`https:` URLs;
- never reads, returns or fills password fields;
- never fills one-time-code (2FA) fields.

## Transport

Newline-delimited JSON (one object per line), UTF-8, over stdin/stdout. stderr is for logs only and is never parsed. stdout lines must be at most 2 MB.

- **Request** (Rust → sidecar): `{"id": 7, "method": "open", "params": {...}}`
- **Success** (sidecar → Rust): `{"id": 7, "ok": true, "result": {...}}`
- **Error** (sidecar → Rust): `{"id": 7, "ok": false, "error": {"code": "not_found", "message": "Spanish text"}}`
- **Ready** (sent once at startup, before any request): `{"event": "ready", "version": 1}`

Error codes: `bad_request`, `not_found` (element ref unknown or stale), `forbidden` (password or 2FA field, non-http URL), `timeout`, `navigation_failed`, `browser_closed`, `internal`.

Every result that reflects a page includes:

```json
"page": { "url": "https://…", "title": "…", "challenge": null }
```

`challenge` is `null` or one of:

| Value | Detected when |
|---|---|
| `"captcha"` | reCAPTCHA/hCaptcha/Turnstile iframes, or "verify you are human" texts |
| `"2fa"` | `autocomplete="one-time-code"`, or 2-step verification texts in es/en |
| `"login"` | a visible password field on the current page |

When `challenge` is not null, the Rust core pauses the task and asks the user to act in the browser window. It never tries to solve the challenge.

## Methods

| Method | Params | Result |
|---|---|---|
| `ping` | `{}` | `{"version": 1}` |
| `open` | `{"url": string}` | `{"page": Page}`. Navigates the single active tab (waitUntil `domcontentloaded`, 30 s timeout). |
| `snapshot` | `{"maxChars"?: number (default 20000, max 60000)}` | See below |
| `describe` | `{"ref": string}` | See below |
| `click` | `{"ref": string}` | `{"page": Page}` |
| `fill` | `{"ref": string, "text": string (≤ 10000)}` | `{"page": Page}`. `forbidden` for password, one-time-code or hidden fields. |
| `select` | `{"ref": string, "value": string}` | `{"page": Page}` |
| `press` | `{"key": "Enter" \| "Tab" \| "Escape" \| "ArrowDown" \| "ArrowUp", "ref"?: string}` | `{"page": Page}` |
| `download` | `{"ref": string}` | `{"file": string (absolute path in --downloads), "suggestedName": string, "size": number, "page": Page}` |
| `blank` | `{}` | `{"page": Page}`. Navigates the active tab to `about:blank` (the only non-http(s) URL the sidecar ever loads). The Rust core calls it when an action left the browser on a page that is not allowed (not http(s), not in the allowlist, or financial). |
| `focus_window` | `{}` | `{}`. Brings the browser window to the front so the user can act. |
| `close` | `{}` | `{}`. Closes the browser, then the process exits 0. |

### `snapshot` result

```json
{
  "page": Page,
  "text": string,
  "truncated": boolean,
  "elements": [
    { "ref": "e12", "role": "button", "name": "Enviar", "tag": "button", "type": "submit",
      "href": null, "isPassword": false, "isOtp": false, "disabled": false,
      "inForm": true, "inListRow": false, "isEditable": false }
  ]
}
```

- `text` is the **visible** text of the page (`innerText` of `body`). Elements hidden by CSS, `aria-hidden`, zero size, off-screen or with `color` equal to the background are excluded when practical. This reduces hidden prompt injection, but it is **not** the security guarantee: the Rust core still wraps everything as `<datos_no_confiables>`.
- `elements` lists up to 300 elements with a stable `ref` until the next navigation. Interactive ones (links, buttons, inputs, selects, textareas, `[role=button]`, `[contenteditable]`) come first and are never displaced by the cap; then navigation elements (`[role=listitem|row|gridcell|tab|option|treeitem]`, e.g. WhatsApp Web chat rows) also get refs so they can be clicked.
- Every element carries `inForm` (inside a `<form>`), `inListRow` (element or ancestor has role listitem/row/gridcell/option/treeitem, or is inside `li`/`tr`) and `isEditable` (input except button types, textarea, select, contenteditable).
- The value of a password input is **never** included.

### `describe` result

```json
{
  "ref": "e12", "role": "button", "name": "Enviar", "text": "Enviar",
  "tag": "button", "type": "submit", "href": null, "formAction": "https://…",
  "isSubmit": true, "isPassword": false, "isOtp": false,
  "inForm": true, "inListRow": false, "isEditable": false, "page": Page
}
```

The Rust core calls `describe` from `prepare()` to classify the action before policy:

- **dangerous** (always confirmed): the label matches send, publish, delete, accept or invite words, or the element submits a form.
- **blocked**: the label is a purchase or payment text.
- **modify**: anything else.

Hardening contracts the Rust core relies on:

- `href` in `snapshot`/`describe` is always the **resolved absolute** URL (`el.href`), never the raw attribute. The core treats any non-empty `href` as a URL target and refuses `javascript:`, `data:`, `blob:`, `file:` links.
- After open/click/navigate/submit/press (and when a popup becomes the active page) the core checks `page.url`; if it is off-list it sends `blank`.
- Error `message` texts are for logs: the core never shows them to the model (it maps each `code` to a fixed Spanish text).

## Lifecycle

- **Idle:** the Rust core sends `close` after 5 minutes without requests.
- **Stop:** the Rust core kills the whole process tree with a Job Object.
- **Single instance:** one sidecar per app. The profile directory is locked while Edge runs, so the manual-login window (plain `msedge.exe --user-data-dir=<profile>`, no automation) and the sidecar never run at the same time.
