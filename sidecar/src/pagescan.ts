// Runs INSIDE the page (serialized by Playwright): must be fully self-contained.
export interface ScanOptions { snapshot: boolean; maxChars: number; ref: string | null }
export interface ElementInfo {
  ref: string; role: string; name: string; text: string; tag: string; type: string | null;
  href: string | null; formAction: string | null; isSubmit: boolean; isPassword: boolean; isOtp: boolean;
  isHidden: boolean; disabled: boolean;
  inForm: boolean; inListRow: boolean; isEditable: boolean;
}
export interface ScanResult {
  challenge: 'captcha' | '2fa' | 'login' | null;
  text: string; truncated: boolean; elements: ElementInfo[]; described: ElementInfo | null;
}

export function scan(o: ScanOptions): ScanResult {
  const w = window as any;
  const OTP_RE = /otp|totp|2fa|one[-_ ]?time|verification[-_ ]?code|codigo[-_ ]?de[-_ ]?verificaci|c[oó]digo de verificaci/i;
  const SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'TEXTAREA', 'SELECT', 'HEAD', 'IFRAME', 'OBJECT', 'CANVAS', 'SVG', 'INPUT']);

  const parseColor = (s: string): [number, number, number, number] | null => {
    const m = /rgba?\(([^)]+)\)/.exec(s);
    if (!m || !m[1]) return null;
    const p = m[1].split(/[\s,\/]+/).filter(Boolean).map(Number);
    return [p[0] ?? 0, p[1] ?? 0, p[2] ?? 0, p.length > 3 ? (p[3] as number) : 1];
  };
  const bgOf = (el: Element | null): [number, number, number] => {
    for (let e = el; e; e = e.parentElement) {
      const c = parseColor(getComputedStyle(e).backgroundColor);
      if (c && c[3] > 0.5) return [c[0], c[1], c[2]];
    }
    return [255, 255, 255];
  };
  const hiddenSelf = (el: Element, st: CSSStyleDeclaration): boolean => {
    if (st.display === 'none') return true;
    if (el.getAttribute('aria-hidden') === 'true' || el.hasAttribute('hidden')) return true;
    if (parseFloat(st.opacity) < 0.01) return true;
    if (parseFloat(st.fontSize) === 0) return true;
    if (st.display === 'contents') return false;
    const r = el.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) return true;
    if ((r.width === 0 || r.height === 0) && st.overflow !== 'visible') return true;
    if (r.right + w.scrollX <= 0 || r.bottom + w.scrollY <= 0 || r.left + w.scrollX > 10000) return true;
    return false;
  };

  const out: string[] = [];
  let len = 0;
  let full = false;
  const push = (s: string) => { out.push(s); len += s.length; if (len > o.maxChars * 2 + 200) full = true; };
  const walk = (node: Node): void => {
    if (full) return;
    if (node.nodeType === 3) {
      const p = node.parentElement;
      if (!p) return;
      const st = getComputedStyle(p);
      if (st.visibility !== 'visible') return;
      const c = parseColor(st.color);
      if (c) {
        if (c[3] < 0.05) return;
        const b = bgOf(p);
        if (Math.abs(c[0] - b[0]) < 3 && Math.abs(c[1] - b[1]) < 3 && Math.abs(c[2] - b[2]) < 3) return;
      }
      const t = (node.textContent ?? '').replace(/[ \t\r\n\u00a0]+/g, ' ');
      if (t.trim()) push(t);
      return;
    }
    if (node.nodeType !== 1) return;
    const el = node as Element;
    if (SKIP.has(el.tagName.toUpperCase())) return;
    const st = getComputedStyle(el);
    if (hiddenSelf(el, st)) return;
    const block = !st.display.startsWith('inline') || el.tagName === 'BR';
    if (block) push('\n');
    el.childNodes.forEach(walk);
    if (block) push('\n');
  };

  const isVisible = (el: Element): boolean => {
    const cv = (el as any).checkVisibility;
    if (typeof cv === 'function' && !cv.call(el, { opacityProperty: true, visibilityProperty: true })) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  };
  const clip = (s: string) => s.replace(/\s+/g, ' ').trim().slice(0, 200);
  const nameOf = (el: Element): string => {
    const h = el as HTMLInputElement;
    const al = el.getAttribute('aria-label');
    if (al) return clip(al);
    const lb = el.getAttribute('aria-labelledby');
    if (lb) {
      const t = lb.split(/\s+/).map((i) => document.getElementById(i)?.textContent ?? '').join(' ');
      if (clip(t)) return clip(t);
    }
    const tag = el.tagName.toLowerCase();
    if (tag === 'input' && /^(submit|button|reset)$/.test(h.type)) return clip(h.value || '');
    if (tag === 'input' || tag === 'select' || tag === 'textarea') {
      const l = h.labels ? Array.from(h.labels).map((x) => x.textContent ?? '').join(' ') : '';
      if (clip(l)) return clip(l);
      return clip(h.placeholder || el.getAttribute('title') || h.name || '');
    }
    return clip((el as HTMLElement).innerText || el.textContent || el.getAttribute('title') || el.getAttribute('alt') || '');
  };
  const roleOf = (el: Element): string => {
    const r = el.getAttribute('role');
    if (r) return r;
    const tag = el.tagName.toLowerCase();
    const t = (el as HTMLInputElement).type;
    if (tag === 'a') return 'link';
    if (tag === 'button') return 'button';
    if (tag === 'select') return 'combobox';
    if (tag === 'input') return /^(submit|button|image|reset)$/.test(t) ? 'button' : t === 'checkbox' ? 'checkbox' : t === 'radio' ? 'radio' : 'textbox';
    return 'textbox';
  };
  const LISTROW_SEL = '[role=listitem],[role=row],[role=gridcell],[role=option],[role=treeitem],li,tr';
  const infoOf = (el: Element, ref: string): ElementInfo => {
    const h = el as any;
    const tag = el.tagName.toLowerCase();
    const type = tag === 'input' || tag === 'button' ? (h.type || null) : null;
    const isPassword = tag === 'input' && h.type === 'password';
    const auto = (el.getAttribute('autocomplete') || '').toLowerCase();
    const otpAttrs = [el.getAttribute('name'), el.id, el.getAttribute('aria-label'), el.getAttribute('placeholder')].join(' ');
    const isOtp = tag === 'input' && !isPassword && (auto.includes('one-time-code') || OTP_RE.test(otpAttrs));
    const hasForm = !!(h.form || el.hasAttribute('form'));
    const isSubmit = (tag === 'button' && h.type === 'submit' && hasForm) || (tag === 'input' && (h.type === 'submit' || h.type === 'image') && hasForm);
    const formAction = isSubmit ? (h.formAction || h.form?.action || null) : (h.form ? h.form.action || null : null);
    const inputLike = tag === 'input' || tag === 'textarea' || tag === 'select';
    return {
      ref, role: roleOf(el), name: nameOf(el),
      text: inputLike ? '' : clip((el as HTMLElement).innerText || el.textContent || ''),
      tag, type, href: tag === 'a' ? (el as HTMLAnchorElement).href || null : null, formAction,
      isSubmit, isPassword, isOtp, isHidden: tag === 'input' && h.type === 'hidden',
      disabled: !!h.disabled,
      inForm: !!(h.form || el.closest('form')),
      inListRow: !!el.closest(LISTROW_SEL),
      isEditable: (tag === 'input' && !/^(submit|button|reset|image|hidden)$/.test(h.type)) || tag === 'textarea' || tag === 'select' || !!h.isContentEditable,
    };
  };

  const result: ScanResult = { challenge: null, text: '', truncated: false, elements: [], described: null };

  if (o.ref !== null) {
    const el = document.querySelector(`[data-farrx-ref="${o.ref}"]`);
    if (el) result.described = infoOf(el, o.ref);
  }

  if (o.snapshot && document.body) {
    walk(document.body);
    let t = out.join('').replace(/ *\n */g, '\n').replace(/ {2,}/g, ' ').replace(/\n{3,}/g, '\n\n').trim();
    if (t.length > o.maxChars || full) { t = t.slice(0, o.maxChars); result.truncated = true; }
    result.text = t;
    const sel = 'a[href], button, input, select, textarea, [role=button], [contenteditable=""], [contenteditable="true"]';
    const navSel = '[role=listitem], [role=row], [role=gridcell], [role=tab], [role=option], [role=treeitem]';
    const seen = new Set<Element>();
    // Interactive elements first, then navigation roles, so the 300 cap never drops inputs/buttons/links.
    for (const q of [sel, navSel]) {
      for (const el of Array.from(document.querySelectorAll(q))) {
        if (result.elements.length >= 300) break;
        if (seen.has(el)) continue;
        seen.add(el);
        if ((el as HTMLInputElement).type === 'hidden' || !isVisible(el)) continue;
        let ref = el.getAttribute('data-farrx-ref');
        if (!ref) { w.__farrxN = (w.__farrxN || 0) + 1; ref = 'e' + w.__farrxN; el.setAttribute('data-farrx-ref', ref); }
        result.elements.push(infoOf(el, ref));
      }
    }
  }

  try {
    const body = (document.body?.innerText || '').toLowerCase();
    const frames = Array.from(document.querySelectorAll('iframe')).some((f) => /recaptcha|hcaptcha\.com|challenges\.cloudflare\.com/i.test(f.src || f.getAttribute('src') || ''));
    const captchaText = ['verify you are human', 'no soy un robot', 'verifica que eres humano'].some((s) => body.includes(s));
    const otpInput = Array.from(document.querySelectorAll('input')).some((i) => {
      if (i.type === 'password' || i.type === 'hidden') return false;
      const auto = (i.getAttribute('autocomplete') || '').toLowerCase();
      if (auto.includes('one-time-code')) return true;
      return isVisible(i) && OTP_RE.test([i.name, i.id, i.getAttribute('aria-label'), i.placeholder].join(' '));
    });
    const tfaText = ['verificación en 2 pasos', 'verificacion en 2 pasos', '2-step verification', 'código de verificación', 'codigo de verificacion', 'two-factor'].some((s) => body.includes(s));
    const pw = Array.from(document.querySelectorAll('input[type=password]')).some(isVisible);
    result.challenge = frames || captchaText ? 'captcha' : otpInput || tfaText ? '2fa' : pw ? 'login' : null;
  } catch { /* best effort */ }
  return result;
}
