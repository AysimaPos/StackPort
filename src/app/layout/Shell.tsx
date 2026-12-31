import { useState } from 'react';
import { Outlet } from 'react-router';
import { CommandPalette } from '../palette/CommandPalette';
import { usePaletteShortcut } from '../palette/usePaletteShortcut';
import { Sidebar } from './Sidebar';
import { JobsDrawer } from './JobsDrawer';
import styles from './Shell.module.css';

export function Shell() {
  const [jobsOpen, setJobsOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  usePaletteShortcut(setPaletteOpen);
  return (
    <div className={styles.shell}>
      <Sidebar onToggleJobs={() => setJobsOpen((v) => !v)} onOpenPalette={() => setPaletteOpen(true)} />
      <div className={styles.sheet}>
        <main className={styles.content}>
          <Outlet />
        </main>
      </div>
      <JobsDrawer open={jobsOpen} onClose={() => setJobsOpen(false)} />
      {paletteOpen ? <CommandPalette onClose={() => setPaletteOpen(false)} /> : null}
    </div>
  );
}
