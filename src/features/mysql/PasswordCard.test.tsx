import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { PasswordCard } from './PasswordCard';
import { stubConfirm } from '../../test/confirm';

const props = () => ({
  canReset: true,
  saving: false,
  changeError: null,
  resetError: null,
  onChangePassword: vi.fn().mockResolvedValue(true),
  onResetPassword: vi.fn().mockResolvedValue(true),
  onClearChangeError: vi.fn(),
  onClearResetError: vi.fn(),
});

test('a new password shorter than six characters never reaches the backend', async () => {
  const handlers = props();
  render(<PasswordCard {...handlers} />);
  // WebKit's interactive validation would refuse to fire `submit` on a `minlength` violation and
  // show its own OS-language bubble, so `submitChange` — and the Turkish sentence — would never
  // run in the shipped app. jsdom does not implement that step, so the attribute is the assertion.
  expect(screen.getByRole('form', { name: 'Şifreyi değiştir' })).toHaveAttribute('novalidate');
  const form = within(screen.getByRole('form', { name: 'Şifreyi değiştir' }));
  const confirm = stubConfirm(true);

  await userEvent.type(form.getByLabelText('Yeni şifre'), '1234');
  await userEvent.type(form.getByLabelText('Yeni şifre (tekrar)'), '1234');
  await userEvent.click(form.getByRole('button', { name: 'Şifreyi değiştir' }));

  // `validate_new_password` refuses it too, but a round trip to say so is a worse way to learn:
  // below six characters `redact_password` deliberately does nothing, so a short password can
  // leak into the error output the UI then renders.
  expect(screen.getByText('Şifre en az 6 karakter olmalı')).toBeInTheDocument();
  expect(handlers.onChangePassword).not.toHaveBeenCalled();
  expect(confirm).not.toHaveBeenCalled();
  expect(form.getByLabelText('Yeni şifre')).toHaveAttribute('minlength', '6');
});

test('an empty new password is "no password", not a short one', async () => {
  const handlers = props();
  render(<PasswordCard {...handlers} />);
  const form = within(screen.getByRole('form', { name: 'Şifreyi değiştir' }));
  stubConfirm(true);

  await userEvent.type(form.getByLabelText('Mevcut şifre'), 'eskisifre');
  await userEvent.click(form.getByRole('button', { name: 'Şifreyi değiştir' }));

  expect(screen.queryByText('Şifre en az 6 karakter olmalı')).toBeNull();
  expect(handlers.onChangePassword).toHaveBeenCalledWith('eskisifre', '');
});

test('the reset form holds the same minimum', async () => {
  const handlers = props();
  render(<PasswordCard {...handlers} />);
  expect(screen.getByRole('form', { name: 'Şifreyi sıfırla' })).toHaveAttribute('novalidate');
  const form = within(screen.getByRole('form', { name: 'Şifreyi sıfırla' }));
  const confirm = stubConfirm(true);

  await userEvent.type(form.getByLabelText('Yeni şifre'), 'abc');
  await userEvent.type(form.getByLabelText('Yeni şifre (tekrar)'), 'abc');
  await userEvent.click(form.getByRole('button', { name: 'Şifreyi sıfırla' }));

  expect(screen.getByText('Şifre en az 6 karakter olmalı')).toBeInTheDocument();
  expect(handlers.onResetPassword).not.toHaveBeenCalled();
  expect(confirm).not.toHaveBeenCalled();
  expect(form.getByLabelText('Yeni şifre')).toHaveAttribute('minlength', '6');
});

test('the current-password field carries no minimum: it is whatever the server already has', () => {
  render(<PasswordCard {...props()} />);
  const form = within(screen.getByRole('form', { name: 'Şifreyi değiştir' }));

  expect(form.getByLabelText('Mevcut şifre')).not.toHaveAttribute('minlength');
});
