import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { RootStep } from './RootStep';
import { useSetupStore } from '../../stores/setup';

test('shows backend validation errors inline', async () => {
  mockIPC((cmd) => {
    if (cmd === 'setup_create_root')
      throw {
        kind: 'invalidInput',
        message: 'Kök klasör yolunda boşluk olamaz',
        hint: 'Boşluksuz bir yol seç',
      };
    return undefined;
  });
  useSetupStore.setState({
    info: { configured: false, rootPath: null, defaultRoot: '/Applications/StackPort', language: 'tr', setup: null },
  });
  const onNext = vi.fn();
  render(<RootStep onNext={onNext} />);
  expect(screen.getByDisplayValue('/Applications/StackPort')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Klasörü oluştur ve devam et' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('Kök klasör yolunda boşluk olamaz');
  expect(onNext).not.toHaveBeenCalled();
});

// The wizard's new "Geri" chain can reach this step on an app that is already set up (rerun setup
// → packages → Geri → system → Geri → root). There is nothing to create there, so the button must
// not say there is.
test('the root step does not promise a creation on a configured app', () => {
  mockIPC(() => undefined);
  useSetupStore.setState({
    info: {
      configured: true,
      rootPath: '/Applications/StackPort',
      defaultRoot: '/Applications/StackPort',
      language: 'tr',
      setup: null,
    },
  });
  render(<RootStep onNext={vi.fn()} />);
  expect(screen.getByRole('button', { name: 'Devam et' })).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Klasörü oluştur ve devam et' })).not.toBeInTheDocument();
});
