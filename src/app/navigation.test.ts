import type { ServiceState, ServiceStatus } from '../types';
import { familyState } from './navigation';

const service = (id: string, state: ServiceState): ServiceStatus => ({
  id, name: id, kind: 'x', version: null, state, pid: null, startedAt: null, message: null,
  error: null, autostart: false, endpoint: null, restarts: 0, supportsReload: false,
});

test('a family shows its most urgent state and stays silent when it is not installed', () => {
  const services = [service('php-8.3', 'stopped'), service('php-8.4', 'running'), service('nginx', 'stopped')];
  expect(familyState(services, 'php')).toBe('running');
  expect(familyState([...services, service('php-8.5', 'failed')], 'php')).toBe('failed');
  expect(familyState(services, 'nginx')).toBe('stopped');
  expect(familyState(services, 'mysql')).toBeNull();
});
