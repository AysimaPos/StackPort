import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, expect, test } from 'vitest';
import { paletteCommands } from '../app/palette/commands';
import { ServicesSummaryCard } from '../features/dashboard/ServicesSummaryCard';
import { setLanguage } from '../i18n';
import type { ServiceStatus } from '../types';
import { displayName } from './names';

// The names exactly as the backend sends them, whatever the language of the app is.
const dns = { id: 'dns', name: 'Yerleşik DNS', state: 'running', version: null } as ServiceStatus;
const cacert = { id: 'cacert', name: 'CA sertifika paketi' };

beforeEach(() => setLanguage('en'));
afterEach(() => setLanguage('tr'));

test('a name that is a description follows the language, a product name stays as it is', () => {
  expect(displayName(dns)).toBe('Built-in DNS');
  expect(displayName(cacert)).toBe('CA certificate bundle');
  expect(displayName({ id: 'nginx', name: 'Nginx 1.30.9' })).toBe('Nginx 1.30.9');
  setLanguage('tr');
  expect(displayName(dns)).toBe('Yerleşik DNS');
  expect(displayName(cacert)).toBe('CA sertifika paketi');
});

test('the dashboard and the command window use it', () => {
  render(
    <MemoryRouter>
      <ServicesSummaryCard services={[dns]} />
    </MemoryRouter>,
  );
  expect(screen.getByText('Built-in DNS')).toBeInTheDocument();
  const titles = paletteCommands({ services: [dns], sites: null }).map((c) => c.title);
  expect(titles.filter((title) => title.includes('DNS') && title !== 'DNS')).not.toHaveLength(0);
  expect(titles.join()).not.toContain('Yerleşik');
});
