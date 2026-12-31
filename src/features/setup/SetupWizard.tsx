import { useState } from 'react';
import { Icon, type IconName } from '../../components/Icon/Icon';
import { t, type MessageKey } from '../../i18n';
import { useSetupStore } from '../../stores/setup';
import type { SetupInfo } from '../../types';
import { RootStep } from './RootStep';
import { SystemStep } from './SystemStep';
import { PackagesStep } from './PackagesStep';
import { StartupStep } from './StartupStep';
import { DoneStep } from './DoneStep';
import styles from './SetupWizard.module.css';

type Step = 'root' | 'system' | 'packages' | 'startup' | 'done';

const STEPS: Array<{ id: Step; title: MessageKey; icon: IconName }> = [
  { id: 'root', title: 'setup.rootTitle', icon: 'folder' },
  { id: 'system', title: 'setup.systemTitle', icon: 'shield' },
  { id: 'packages', title: 'setup.packagesTitle', icon: 'package' },
  { id: 'startup', title: 'setup.startupTitle', icon: 'play' },
  { id: 'done', title: 'setup.doneTitle', icon: 'check' },
];

// The root step always precedes system prep; once the root exists, a still-pending DNS or SSL
// step sends the wizard back to system prep (e.g. it was skipped past on a previous run). A
// still-pending PATH or login-item answer means the wizard was interrupted before step 4, so
// that is where it resumes (spec §3.2). `setup.packages` is deliberately not consulted: the
// backend has no slot it ever flips for it (`commands::setup::skippable_slot`), so it would
// answer "pending" forever and no resume could ever reach the startup step.
function initialStep(info: SetupInfo | null): Step {
  if (!info?.configured) return 'root';
  const setup = info.setup;
  if (setup?.dns === 'pending' || setup?.ssl === 'pending') return 'system';
  if (setup?.path === 'pending' || setup?.autostart === 'pending') return 'startup';
  return 'packages';
}

export function SetupWizard() {
  const info = useSetupStore((s) => s.info);
  const [step, setStep] = useState<Step>(() => initialStep(info));
  // Every step but the first can be walked back. `initialStep` resumes where the wizard was
  // interrupted — and "Sistem kurulumunu yeniden çalıştır" lands on `packages`, because a rerun
  // leaves every step state as it was — so without this the steps it skipped past would be
  // unreachable for that run, whatever the danger zone's own sentence promises.
  const back = (to: Step) => () => setStep(to);
  const current = STEPS.findIndex(({ id }) => id === step);
  return (
    <div className={styles.wizard}>
      <div className={styles.titlebar} data-tauri-drag-region />
      <aside className={styles.rail}>
        <p className={styles.railTitle}>{t('setup.title')}</p>
        <ol className={styles.steps} aria-label={t('setup.title')}>
          {STEPS.map(({ id, title, icon }, index) => (
            <li
              key={id}
              className={index === current ? styles.current : index < current ? styles.done : undefined}
              aria-current={index === current ? 'step' : undefined}
            >
              <span className={styles.tile} aria-hidden="true">
                <Icon name={index < current ? 'check' : icon} size={17} />
              </span>
              {t(title)}
            </li>
          ))}
        </ol>
      </aside>
      <main className={styles.panel}>
        {step === 'root' ? <RootStep onNext={() => setStep('system')} /> : null}
        {step === 'system' ? <SystemStep onNext={() => setStep('packages')} onBack={back('root')} /> : null}
        {step === 'packages' ? (
          <PackagesStep onNext={() => setStep('startup')} onBack={back('system')} />
        ) : null}
        {step === 'startup' ? <StartupStep onNext={() => setStep('done')} onBack={back('packages')} /> : null}
        {step === 'done' ? <DoneStep onBack={back('startup')} /> : null}
      </main>
    </div>
  );
}
