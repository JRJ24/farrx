import { describe, expect, it } from 'vitest';
import {
  allowedLabel,
  formatChecked,
  siteFormToInput,
  statusLabel,
  statusTone,
  validateSiteForm,
  emptySiteForm,
  sessionNote,
} from '../../src/lib/webAccounts';
import type { WebAccountView } from '../../src/shared/types';

const acct = (over: Partial<WebAccountView> = {}): WebAccountView => ({
  id: 'gmail',
  name: 'Gmail',
  kind: 'gmail',
  url: 'https://mail.google.com/',
  domain: 'mail.google.com',
  builtin: true,
  readOnlyFixed: false,
  allowed: false,
  allowedReadOnly: null,
  status: 'unverified',
  detail: null,
  checkedAt: null,
  ...over,
});

describe('status labels', () => {
  it('uses the four labels of the spec', () => {
    expect(statusLabel(acct())).toBe('No verificado');
    expect(statusLabel(acct({ status: 'connected' }))).toBe('Conectado');
    expect(statusLabel(acct({ status: 'no_session' }))).toBe('Sin sesión');
    expect(statusLabel(acct({ status: 'error', detail: 'La página tardó demasiado en cargar.' }))).toBe(
      'No se pudo verificar: La página tardó demasiado en cargar.',
    );
    expect(statusLabel(acct({ status: 'error', detail: null }))).toBe('No se pudo verificar');
    expect(
      statusLabel(
        acct({
          status: 'error',
          detail: 'El perfil de navegador de Farrx está en uso por otra ventana de Edge. Ciérrala y vuelve a intentarlo.',
        }),
      ),
    ).toBe(
      'No se pudo verificar: El perfil de navegador de Farrx está en uso por otra ventana de Edge. Ciérrala y vuelve a intentarlo.',
    );
  });

  it('has a tone per status', () => {
    expect(statusTone('connected')).toBe('green');
    expect(statusTone('no_session')).toBe('amber');
    expect(statusTone('error')).toBe('red');
    expect(statusTone('unverified')).toBe('gray');
  });

  it('formats the last check time or says it never ran', () => {
    expect(formatChecked(null)).toBe('Sin comprobar');
    expect(formatChecked('no es una fecha')).toBe('Sin comprobar');
    expect(formatChecked('2026-03-05T14:07:00.000Z')).toMatch(/^Comprobado /);
  });
});

describe('allowed-domain label', () => {
  it('says whether Farrx may use the service and at which level', () => {
    expect(allowedLabel(acct())).toBe('Farrx aún no puede usar este servicio');
    expect(allowedLabel(acct({ allowed: true, allowedReadOnly: true }))).toBe('Farrx puede usarlo: solo lectura');
    expect(allowedLabel(acct({ allowed: true, allowedReadOnly: false }))).toBe('Farrx puede usarlo: lectura y escritura');
  });

  it('explains the shared Google session', () => {
    expect(sessionNote(acct({ kind: 'gmail' }))).toMatch(/Drive/);
    expect(sessionNote(acct({ kind: 'drive' }))).toMatch(/Gmail/);
    expect(sessionNote(acct({ kind: 'whatsapp' }))).toMatch(/QR/);
    expect(sessionNote(acct({ kind: 'asana' }))).toBeNull();
    expect(sessionNote(acct({ kind: 'custom' }))).toBeNull();
  });
});

describe('site form validation', () => {
  const ok = { name: 'Mi CRM', url: 'https://crm.example.com/inicio', readOnly: true };

  it('accepts a valid https site', () => {
    expect(validateSiteForm(ok)).toBeNull();
    expect(siteFormToInput({ ...ok, name: '  Mi CRM ', url: ' https://crm.example.com/inicio ' })).toEqual(ok);
  });

  it('starts read-only', () => {
    expect(emptySiteForm()).toEqual({ name: '', url: '', readOnly: true });
  });

  it('rejects a missing or too long name', () => {
    expect(validateSiteForm({ ...ok, name: ' ' })).toBe('El nombre debe tener entre 1 y 60 caracteres.');
    expect(validateSiteForm({ ...ok, name: 'x'.repeat(61) })).toBe('El nombre debe tener entre 1 y 60 caracteres.');
  });

  it('requires https, no credentials and a real domain', () => {
    expect(validateSiteForm({ ...ok, url: 'http://crm.example.com/' })).toBe('La dirección debe empezar por https://.');
    expect(validateSiteForm({ ...ok, url: 'crm.example.com' })).toBe('La dirección no es válida.');
    expect(validateSiteForm({ ...ok, url: 'https://a:b@crm.example.com/' })).toBe('La dirección no puede incluir usuario ni contraseña.');
    expect(validateSiteForm({ ...ok, url: 'https://localhost/' })).toBe(
      'La dirección debe tener un dominio válido (ej.: https://miempresa.com/).',
    );
  });
});
