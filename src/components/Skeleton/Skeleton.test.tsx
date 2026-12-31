import { render } from '@testing-library/react';
import { Skeleton } from './Skeleton';

test('is hidden from assistive tech', () => {
  const { container } = render(<Skeleton />);
  const el = container.firstElementChild;
  expect(el).toHaveAttribute('aria-hidden', 'true');
  expect(el).toHaveClass('skeleton');
});

test('merges a consumer className and exposes a circle variant', () => {
  const { container } = render(<Skeleton className="avatar-slot" />);
  expect(container.firstElementChild).toHaveClass('skeleton', 'avatar-slot');
  const { container: round } = render(<Skeleton circle className="avatar-slot" />);
  expect(round.firstElementChild).toHaveClass('circle');
});
