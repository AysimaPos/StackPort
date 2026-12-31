import { useRef, useState, type FormEvent } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Field } from '../../components/Field/Field';
import { Modal } from '../../components/Modal/Modal';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t, type MessageKey } from '../../i18n';
import { reportError, useToasts } from '../../stores/toasts';
import type { ConfigPatch, Consequence, Ports, SettingsView } from '../../types';
import { ConsequenceList } from './ConsequenceList';
import styles from './SettingsPage.module.css';

interface PortsCardProps {
  view: SettingsView;
  saving: boolean;
  /** Something dangerous is running elsewhere on the page (an uninstall): the save is out of
   *  reach, but nothing here is in flight — so the button goes disabled, never busy. */
  locked?: boolean;
  /** The raw `settings_preview` call — it may reject, and this card reports that itself. */
  onPreview: (patch: ConfigPatch) => Promise<Consequence[]>;
  /** Never rejects: the page owns the toast, the applied list and the pending panel. */
  onSave: (patch: ConfigPatch) => Promise<void>;
}

type PortKey = keyof Ports;
type Draft = Record<PortKey, string>;

const FIELDS: Array<{ key: PortKey; label: MessageKey }> = [
  { key: 'http', label: 'settings.portHttp' },
  { key: 'https', label: 'settings.portHttps' },
  { key: 'mysql', label: 'settings.portMysql' },
  { key: 'dns', label: 'settings.portDns' },
];

/** The same floor `commands::settings_save::validate_config` enforces: a loopback bind below
 *  1024 needs root, and the DNS server is loopback-only by design. */
const MIN_DNS_PORT = 1024;

interface Invalid {
  field: PortKey | null;
  message: string;
}

const draftOf = (ports: Ports): Draft => ({
  http: String(ports.http),
  https: String(ports.https),
  mysql: String(ports.mysql),
  dns: String(ports.dns),
});

/**
 * The backend's rules, checked locally first so the user reads the message before a round trip.
 * The wording is the backend's own, so a rule that is only enforced there (a port some other
 * process holds) still reads as part of the same conversation.
 */
function portOf(raw: string): number | null {
  const trimmed = raw.trim();
  if (!/^\d{1,5}$/.test(trimmed)) return null;
  const value = Number(trimmed);
  return value >= 1 && value <= 65535 ? value : null;
}

function validate(draft: Draft): Invalid | Ports {
  const bad = FIELDS.find(({ key }) => portOf(draft[key]) === null);
  if (bad) return { field: bad.key, message: t('settings.portInvalid') };
  // Spelled out rather than assembled in the loop: a port added to `Ports` later fails to
  // compile here instead of silently arriving as `undefined`.
  const ports: Ports = {
    http: portOf(draft.http) ?? 0,
    https: portOf(draft.https) ?? 0,
    mysql: portOf(draft.mysql) ?? 0,
    dns: portOf(draft.dns) ?? 0,
  };
  if (ports.dns < MIN_DNS_PORT) return { field: 'dns', message: t('settings.portDnsLow') };
  if (new Set(Object.values(ports)).size !== FIELDS.length)
    return { field: null, message: t('settings.portDuplicate') };
  return ports;
}

/** Only what actually changed, so a save never carries a value the user did not touch. */
function patchOf(next: Ports, before: Ports): ConfigPatch | null {
  const changed = FIELDS.filter(({ key }) => next[key] !== before[key]);
  if (changed.length === 0) return null;
  return { ports: Object.fromEntries(changed.map(({ key }) => [key, next[key]])) };
}

export function PortsCard({ view, saving, locked = false, onPreview, onSave }: PortsCardProps) {
  const ports = view.config.ports;
  const saved = draftOf(ports);
  const [draft, setDraft] = useState<Draft>(saved);
  const [invalid, setInvalid] = useState<Invalid | null>(null);
  // See GeneralCard: the saved ports win once they change, unless the user is mid-edit.
  const seen = useRef(saved);
  if (JSON.stringify(seen.current) !== JSON.stringify(saved)) {
    const untouched = JSON.stringify(draft) === JSON.stringify(seen.current);
    seen.current = saved;
    if (untouched) {
      setDraft(saved);
      setInvalid(null);
    }
  }
  const [checking, setChecking] = useState(false);
  const [consequences, setConsequences] = useState<Consequence[] | null>(null);
  const [confirmed, setConfirmed] = useState<ConfigPatch | null>(null);
  const push = useToasts((s) => s.push);

  const dismiss = () => {
    setConsequences(null);
    setConfirmed(null);
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const result = validate(draft);
    if ('message' in result) {
      setInvalid(result);
      return;
    }
    setInvalid(null);
    const patch = patchOf(result, ports);
    // Silence would read as a broken button; say that there was nothing to save.
    if (!patch) {
      push({ tone: 'info', title: t('settings.noChanges') });
      return;
    }
    setChecking(true);
    try {
      const planned = await onPreview(patch);
      if (planned.length === 0) {
        await onSave(patch);
        return;
      }
      setConsequences(planned);
      setConfirmed(patch);
    } catch (error) {
      reportError(error);
    } finally {
      setChecking(false);
    }
  };

  const apply = async () => {
    const patch = confirmed;
    dismiss();
    if (patch) await onSave(patch);
  };

  const busy = saving || checking;
  return (
    <Card title={t('settings.ports')} description={t('settings.portsHint')}>
      {view.restartRequired ? <ValidationOutput tone="info" title={t('settings.restartRequired')} /> : null}
      {/* `noValidate`: the browser's own constraint bubble is in the system language and would
          replace the message below with an untranslated one — the range is checked here. */}
      <form className={styles.form} onSubmit={submit} aria-label={t('settings.ports')} noValidate>
        {FIELDS.map(({ key, label }) => (
          <Field
            key={key}
            label={t(label)}
            htmlFor={`settings-port-${key}`}
            error={invalid?.field === key ? invalid.message : undefined}
          >
            <input
              id={`settings-port-${key}`}
              className={styles.input}
              type="number"
              min={1}
              max={65535}
              inputMode="numeric"
              value={draft[key]}
              onChange={(e) => setDraft((d) => ({ ...d, [key]: e.target.value }))}
            />
          </Field>
        ))}
        <div className={styles.actions}>
          <Button type="submit" variant="primary" disabled={busy || locked} loading={busy}>
            {t('settings.save')}
          </Button>
        </div>
      </form>
      {invalid && invalid.field === null ? (
        <ValidationOutput title={invalid.message} hint={t('settings.portsHint')} />
      ) : null}
      <Modal
        open={consequences !== null}
        title={t('settings.consequencesTitle')}
        onClose={dismiss}
        actions={
          <>
            <Button variant="ghost" onClick={dismiss}>
              {t('common.cancel')}
            </Button>
            <Button variant="primary" onClick={() => void apply()}>
              {t('settings.applyAnyway')}
            </Button>
          </>
        }
      >
        <p className={styles.hint}>{t('settings.consequencesBody')}</p>
        <ConsequenceList items={consequences ?? []} />
      </Modal>
    </Card>
  );
}
