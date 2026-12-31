import { render, screen } from '@testing-library/react';
import { mockIPC } from '@tauri-apps/api/mocks';
import { App } from '../app/App';

test('renders the app root', async () => {
  mockIPC((cmd) => {
    if (cmd === 'setup_get_state') {
      return { configured: false, rootPath: null, defaultRoot: '/Applications/StackPort', setup: null };
    }
    return undefined;
  });
  render(<App />);
  expect(screen.getByTestId('app')).toBeInTheDocument();
  expect(await screen.findByText('StackPort kurulumu')).toBeInTheDocument();
});
