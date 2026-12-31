import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { TldStatus } from '../../types';
import { DnsTestCard } from './DnsTestCard';

const testTld: TldStatus[] = [{ tld: 'test', resolver: { state: 'ok' } }];
const devTld: TldStatus[] = [{ tld: 'dev', resolver: { state: 'ok' } }];

test('the default host follows the first TLD when the input was never edited', () => {
  const onRunTest = vi.fn().mockResolvedValue(undefined);
  const { rerender } = render(
    <DnsTestCard tlds={testTld} saving={false} test={null} onRunTest={onRunTest} />,
  );
  const host = screen.getByLabelText('Alan adı') as HTMLInputElement;
  expect(host).toHaveValue('stackport.test');

  rerender(<DnsTestCard tlds={devTld} saving={false} test={null} onRunTest={onRunTest} />);
  expect(host).toHaveValue('stackport.dev');
});

test('the default host stops following the TLD list once the user types in it', async () => {
  const onRunTest = vi.fn().mockResolvedValue(undefined);
  const { rerender } = render(
    <DnsTestCard tlds={testTld} saving={false} test={null} onRunTest={onRunTest} />,
  );
  const host = screen.getByLabelText('Alan adı') as HTMLInputElement;
  await userEvent.clear(host);
  await userEvent.type(host, 'custom.test');
  expect(host).toHaveValue('custom.test');

  rerender(<DnsTestCard tlds={devTld} saving={false} test={null} onRunTest={onRunTest} />);
  expect(host).toHaveValue('custom.test');
});
