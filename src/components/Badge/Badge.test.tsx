import { render, screen } from '@testing-library/react';
import { Badge } from './Badge';

test('renders its children with the default neutral tone', () => {
  render(<Badge>Çalışıyor</Badge>);
  const badge = screen.getByText('Çalışıyor');
  expect(badge).toHaveClass('badge', 'neutral');
});

test('keeps applying tone classes', () => {
  render(<Badge tone="danger">Hatalı</Badge>);
  const badge = screen.getByText('Hatalı');
  expect(badge).toHaveClass('danger');
  expect(badge).not.toHaveClass('neutral');
});

test('a dot is rendered before the label only when asked', () => {
  const { rerender } = render(<Badge tone="ok">Hazır</Badge>);
  expect(screen.getByText('Hazır').querySelector('span')).toBeNull();
  rerender(
    <Badge tone="ok" dot>
      Hazır
    </Badge>,
  );
  const badge = screen.getByText('Hazır');
  const dot = badge.querySelector('span');
  expect(dot).not.toBeNull();
  expect(dot).toHaveClass('dot');
  expect(dot).toHaveAttribute('aria-hidden', 'true');
  // The dot must sit before the label, not after it.
  expect(badge.firstChild).toBe(dot);
});
