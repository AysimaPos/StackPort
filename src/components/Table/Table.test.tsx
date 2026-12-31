import { render, screen } from '@testing-library/react';
import { Table } from './Table';

test('renders an accessible table with its own thead/tbody', () => {
  render(
    <Table>
      <thead>
        <tr>
          <th>Servis</th>
        </tr>
      </thead>
      <tbody>
        <tr>
          <td>Nginx</td>
        </tr>
      </tbody>
    </Table>,
  );
  expect(screen.getByRole('table')).toBeInTheDocument();
  expect(screen.getByRole('columnheader', { name: 'Servis' })).toBeInTheDocument();
  expect(screen.getByRole('cell', { name: 'Nginx' })).toBeInTheDocument();
});

test('renders an optional caption', () => {
  render(
    <Table caption="Servisler">
      <tbody>
        <tr>
          <td>PHP</td>
        </tr>
      </tbody>
    </Table>,
  );
  expect(screen.getByRole('caption')).toHaveTextContent('Servisler');
});

test('merges a consumer className with its own', () => {
  const { container } = render(
    <Table className="services">
      <tbody>
        <tr>
          <td>MySQL</td>
        </tr>
      </tbody>
    </Table>,
  );
  expect(container.querySelector('table')).toHaveClass('table', 'services');
});
