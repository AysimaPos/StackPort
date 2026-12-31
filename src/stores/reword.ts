import { useDoctorStore } from './doctor';
import { useJobsStore } from './jobs';
import { usePackagesStore } from './packages';
import { useServicesStore } from './services';
import { useSitesStore } from './sites';

/**
 * Service notes, job titles and reports are sentences the backend wrote, and it words them in the
 * chosen language when it hands them over. After a language change the stores still hold the old
 * ones, so they are asked for again; a page loads its own data anew by itself.
 */
export async function rewordStores(): Promise<void> {
  useSitesStore.setState({ reports: {} });
  const { report, run } = useDoctorStore.getState();
  useDoctorStore.setState({ report: null });
  await Promise.all([
    useServicesStore.getState().refresh(),
    useJobsStore.getState().refresh(),
    usePackagesStore.getState().refresh(),
    report ? run() : undefined,
  ]);
}
