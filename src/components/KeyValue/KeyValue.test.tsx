import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useToasts } from '../../stores/toasts';
import { t } from '../../i18n';
import { KeyValue } from './KeyValue';

const rows = [
  { label: 'PHP', value: '8.4.12', mono: true },
  { label: 'Root', value: '/Applications/StackPort/www', mono: true, copyable: true },
  { label: 'Durum', value: 'Çalışıyor' },
];

const originalClipboard = navigator.clipboard;
let writeText: ReturnType<typeof vi.fn>;

beforeEach(() => {
  writeText = vi.fn().mockResolvedValue(undefined);
  Object.assign(navigator, { clipboard: { writeText } });
  useToasts.setState({ toasts: [] });
});

afterEach(() => {
  Object.assign(navigator, { clipboard: originalClipboard });
});

test('renders a definition list with every label and value', () => {
  const { container } = render(<KeyValue rows={rows} />);
  const list = container.querySelector('dl');
  expect(list).not.toBeNull();
  for (const row of rows) {
    expect(within(list as HTMLElement).getByText(row.label)).toBeInTheDocument();
    expect(within(list as HTMLElement).getByText(row.value)).toBeInTheDocument();
  }
});

test('mono rows mark their value', () => {
  render(<KeyValue rows={rows} />);
  expect(screen.getByText('8.4.12')).toHaveClass('mono');
  expect(screen.getByText('Çalışıyor')).not.toHaveClass('mono');
});

test('only copyable rows offer a copy button', () => {
  render(<KeyValue rows={rows} />);
  expect(screen.getAllByRole('button', { name: t('common.copy') })).toHaveLength(1);
});

test('copying writes to the clipboard, fires onCopied and pushes a toast', async () => {
  const onCopied = vi.fn();
  render(<KeyValue rows={rows} onCopied={onCopied} />);
  await userEvent.click(screen.getByRole('button', { name: t('common.copy') }));
  expect(writeText).toHaveBeenCalledWith('/Applications/StackPort/www');
  await vi.waitFor(() => expect(onCopied).toHaveBeenCalledWith('/Applications/StackPort/www'));
  expect(useToasts.getState().toasts).toEqual([
    expect.objectContaining({ tone: 'ok', title: t('common.copied') }),
  ]);
});

test('a failed copy does not claim success', async () => {
  writeText.mockRejectedValue(new Error('denied'));
  const onCopied = vi.fn();
  render(<KeyValue rows={rows} onCopied={onCopied} />);
  await userEvent.click(screen.getByRole('button', { name: t('common.copy') }));
  await vi.waitFor(() => expect(writeText).toHaveBeenCalled());
  expect(onCopied).not.toHaveBeenCalled();
  expect(useToasts.getState().toasts).toEqual([]);
});
