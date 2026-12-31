import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Button } from '../Button/Button';
import { Banner } from './Banner';

test('shows its message and an optional title', () => {
  render(<Banner tone="info" title="PHP güncellemesi">PHP 8.4.13 kullanılabilir.</Banner>);
  expect(screen.getByText('PHP güncellemesi')).toBeInTheDocument();
  expect(screen.getByText('PHP 8.4.13 kullanılabilir.')).toBeInTheDocument();
});

test('every tone renders with its class', () => {
  const { rerender } = render(<Banner tone="info">mesaj</Banner>);
  expect(screen.getByText('mesaj').closest('[class*="banner"]')).toHaveClass('info');
  rerender(<Banner tone="ok">mesaj</Banner>);
  expect(screen.getByText('mesaj').closest('[class*="banner"]')).toHaveClass('ok');
  rerender(<Banner tone="warn">mesaj</Banner>);
  expect(screen.getByText('mesaj').closest('[class*="banner"]')).toHaveClass('warn');
  rerender(<Banner tone="danger">mesaj</Banner>);
  expect(screen.getByText('mesaj').closest('[class*="banner"]')).toHaveClass('danger');
});

test('info and ok announce politely, warn and danger assertively', () => {
  const { rerender } = render(<Banner tone="info">mesaj</Banner>);
  expect(screen.getByRole('status')).toBeInTheDocument();
  rerender(<Banner tone="ok">mesaj</Banner>);
  expect(screen.getByRole('status')).toBeInTheDocument();
  rerender(<Banner tone="warn">mesaj</Banner>);
  expect(screen.getByRole('alert')).toBeInTheDocument();
  rerender(<Banner tone="danger">mesaj</Banner>);
  expect(screen.getByRole('alert')).toBeInTheDocument();
});

test('the action slot is rendered and interactive', async () => {
  const onClick = vi.fn();
  render(
    <Banner tone="warn" title="Disk dolu" action={<Button onClick={onClick}>Temizle</Button>}>
      Yalnızca 2 GB kaldı.
    </Banner>,
  );
  await userEvent.click(screen.getByRole('button', { name: 'Temizle' }));
  expect(onClick).toHaveBeenCalledTimes(1);
});
