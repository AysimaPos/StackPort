import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { Modal } from './Modal';

test('renders nothing when closed', () => {
  const { container } = render(
    <Modal title="Başlık" open={false} onClose={() => undefined}>
      <p>gövde</p>
    </Modal>,
  );
  expect(container).toBeEmptyDOMElement();
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

test('escapes a containing card and removes its backdrop on unmount', () => {
  const { unmount } = render(
    <section data-testid="containing-card" style={{ contain: 'layout', overflow: 'hidden' }}>
      <Modal title="Başlık" open onClose={() => undefined}>
        <p>gövde</p>
      </Modal>
    </section>,
  );
  // Older WebKit applies layout containment to query containers. A fixed backdrop inside
  // one would cover only that card, so the dialog must render outside its containing host.
  expect(screen.getByTestId('containing-card')).not.toContainElement(screen.getByRole('dialog'));
  expect(screen.getByTestId('modal-backdrop')).toBeInTheDocument();
  unmount();
  expect(screen.queryByTestId('modal-backdrop')).not.toBeInTheDocument();
});

test('labels itself with its heading and traps focus', async () => {
  render(
    <Modal title="Başlık" open onClose={() => undefined} actions={<button type="button">Kaydet</button>}>
      <button type="button">Gövde düğmesi</button>
    </Modal>,
  );
  const dialog = screen.getByRole('dialog');
  expect(dialog).toHaveAttribute('aria-modal', 'true');
  const labelledBy = dialog.getAttribute('aria-labelledby');
  expect(labelledBy).toBeTruthy();
  expect(document.getElementById(labelledBy ?? '')).toHaveTextContent('Başlık');
  // Opening moves focus into the dialog, so the next Tab stays inside it.
  expect(dialog.contains(document.activeElement)).toBe(true);
  const focusable = Array.from(dialog.querySelectorAll('button'));
  expect(focusable.length).toBeGreaterThan(1);
  const first = focusable[0];
  const last = focusable[focusable.length - 1];
  last?.focus();
  await userEvent.tab();
  expect(document.activeElement).toBe(first);
  await userEvent.tab({ shift: true });
  expect(document.activeElement).toBe(last);
});

test('closes on Escape and on a backdrop click, but not on a click inside', async () => {
  const onClose = vi.fn();
  render(
    <Modal title="Başlık" open onClose={onClose}>
      <p>gövde</p>
    </Modal>,
  );
  await userEvent.keyboard('{Escape}');
  expect(onClose).toHaveBeenCalledTimes(1);
  await userEvent.click(screen.getByText('gövde'));
  expect(onClose).toHaveBeenCalledTimes(1);
  await userEvent.click(screen.getByTestId('modal-backdrop'));
  expect(onClose).toHaveBeenCalledTimes(2);
});

/** A dialog is always opened from something; a keyboard user has to land back on it. */
function Harness({ dismissable }: { dismissable?: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Aç
      </button>
      <Modal title="Başlık" open={open} onClose={() => setOpen(false)} dismissable={dismissable}>
        <p>gövde</p>
      </Modal>
    </>
  );
}

test('focus returns to the opener on close', async () => {
  render(<Harness />);
  const opener = screen.getByRole('button', { name: 'Aç' });
  await userEvent.click(opener);
  expect(screen.getByRole('dialog').contains(document.activeElement)).toBe(true);
  await userEvent.keyboard('{Escape}');
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(document.activeElement).toBe(opener);
});

test('a dialog that is not dismissable offers no way out', async () => {
  const onClose = vi.fn();
  render(
    <Modal title="Başlık" open dismissable={false} onClose={onClose}>
      <p>gövde</p>
    </Modal>,
  );
  expect(screen.queryByRole('button', { name: 'Kapat' })).not.toBeInTheDocument();
  await userEvent.keyboard('{Escape}');
  await userEvent.click(screen.getByTestId('modal-backdrop'));
  expect(onClose).not.toHaveBeenCalled();
  expect(screen.getByRole('dialog')).toBeInTheDocument();
});

test('Tab stays inside a dialog that has nothing focusable', async () => {
  // The mid-run uninstall dialog is the real case: no header close, no enabled button. Letting
  // Tab out would hand the keyboard to the page behind the scrim, which is exactly what a
  // non-dismissable dialog must not allow.
  render(
    <Modal title="Başlık" open dismissable={false} onClose={() => undefined}>
      <p>gövde</p>
    </Modal>,
  );
  const dialog = screen.getByRole('dialog');
  expect(document.activeElement).toBe(dialog);
  await userEvent.tab();
  expect(document.activeElement).toBe(dialog);
  await userEvent.tab({ shift: true });
  expect(document.activeElement).toBe(dialog);
});

test('a backdrop click cannot move focus out of a non-dismissable dialog', async () => {
  // A click on the scrim lands on a non-focusable element, so the browser drops focus to <body>.
  // The dialog's own Tab handler never runs from there, and native tab order walks straight into
  // the page behind the scrim — which is exactly what `dismissable={false}` promises it cannot.
  render(
    <>
      <button type="button">Arkadaki</button>
      <Modal title="Başlık" open dismissable={false} onClose={() => undefined}>
        <p>gövde</p>
      </Modal>
    </>,
  );
  const dialog = screen.getByRole('dialog');
  const behind = screen.getByRole('button', { name: 'Arkadaki' });
  await userEvent.click(screen.getByTestId('modal-backdrop'));
  await userEvent.tab();
  expect(document.activeElement).not.toBe(behind);
  expect(dialog.contains(document.activeElement)).toBe(true);
});

test('focus that lands behind a dismissable dialog is pulled back into it', async () => {
  render(
    <>
      <button type="button">Arkadaki</button>
      <Modal title="Başlık" open onClose={() => undefined}>
        <p>gövde</p>
      </Modal>
    </>,
  );
  const dialog = screen.getByRole('dialog');
  screen.getByRole('button', { name: 'Arkadaki' }).focus();
  expect(dialog.contains(document.activeElement)).toBe(true);
});
