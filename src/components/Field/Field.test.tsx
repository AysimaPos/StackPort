import { render, screen } from '@testing-library/react';
import { Field } from './Field';

// The error is announced when it appears (`role="alert"`), but a screen-reader user who tabs back
// into the field afterwards hears the label and the value only — unless the control itself says
// it is invalid and points at the message.
test('an error marks the control invalid and points at the message', () => {
  render(
    <Field label="HTTP portu" error="Port 1 ile 65535 arasında olmalı" htmlFor="port">
      <input id="port" defaultValue="0" />
    </Field>,
  );
  const input = screen.getByLabelText('HTTP portu');
  expect(input).toHaveAttribute('aria-invalid', 'true');
  const describedBy = input.getAttribute('aria-describedby');
  expect(describedBy).toBeTruthy();
  expect(document.getElementById(describedBy ?? '')).toHaveTextContent('Port 1 ile 65535 arasında olmalı');
});

test('a field with no error leaves its control alone', () => {
  render(
    <Field label="HTTP portu" hint="1024 altı port root ister" htmlFor="port">
      <input id="port" defaultValue="80" />
    </Field>,
  );
  const input = screen.getByLabelText('HTTP portu');
  expect(input).not.toHaveAttribute('aria-invalid');
  expect(input).not.toHaveAttribute('aria-describedby');
});
