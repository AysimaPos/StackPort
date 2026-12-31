import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Button } from './Button';

test('calls onClick and disables while loading', async () => {
  const onClick = vi.fn();
  const { rerender } = render(<Button onClick={onClick}>Kur</Button>);
  await userEvent.click(screen.getByRole('button', { name: 'Kur' }));
  expect(onClick).toHaveBeenCalledTimes(1);
  rerender(
    <Button loading onClick={onClick}>
      Kur
    </Button>,
  );
  expect(screen.getByRole('button')).toBeDisabled();
  expect(screen.getByRole('button')).toHaveAttribute('aria-busy', 'true');
});
