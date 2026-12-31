import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { CodeEditor } from './CodeEditor';

test('shows the value and applies an external value change', () => {
  const { rerender } = render(
    <CodeEditor value="memory_limit = 512M" language="ini" label="php.ini" onChange={() => undefined} />,
  );
  const region = screen.getByRole('region', { name: 'php.ini' });
  expect(region.textContent).toContain('memory_limit = 512M');
  rerender(<CodeEditor value="memory_limit = 1G" language="ini" label="php.ini" onChange={() => undefined} />);
  expect(region.textContent).toContain('memory_limit = 1G');
  expect(region.textContent).not.toContain('512M');
});

test('reports edits typed into the document', async () => {
  const onChange = vi.fn();
  render(<CodeEditor value="a" language="nginx" label="http.conf" onChange={onChange} />);
  const content = screen.getByRole('region', { name: 'http.conf' }).querySelector('.cm-content');
  expect(content).not.toBeNull();
  await userEvent.click(content as Element);
  await userEvent.keyboard('b');
  await waitFor(() => expect(onChange).toHaveBeenCalled());
  expect(onChange.mock.lastCall?.[0]).toContain('b');
});

test('read-only editors are marked and not editable', () => {
  render(<CodeEditor value="x" language="nginx" label="nginx.conf" readOnly />);
  const region = screen.getByRole('region', { name: 'nginx.conf' });
  expect(region).toHaveAttribute('data-readonly', 'true');
  expect(region.querySelector('.cm-content')).toHaveAttribute('contenteditable', 'false');
});

// Regression guard for the keyboard escape hatch: CodeMirror's `indentWithTab` would swallow Tab
// and trap a keyboard user inside the editor. The keymap deliberately leaves it out, so Tab keeps
// its browser meaning and no Ctrl+M escape shortcut is needed.
test('Tab moves focus out of the editor instead of indenting', async () => {
  render(
    <>
      <CodeEditor value="a" language="nginx" label="http.conf" onChange={() => undefined} />
      <button type="button">Sonraki</button>
    </>,
  );
  const content = screen.getByRole('region', { name: 'http.conf' }).querySelector('.cm-content');
  expect(content).not.toBeNull();
  await userEvent.click(content as Element);
  expect(document.activeElement).toBe(content);
  await userEvent.tab();
  expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Sonraki' }));
});
