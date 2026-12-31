import { render, screen } from '@testing-library/react';
import { JobsDrawer } from './JobsDrawer';
import { useJobsStore } from '../../stores/jobs';

test('lists running jobs with progress', () => {
  useJobsStore.setState({
    order: ['j1'],
    jobs: {
      j1: {
        id: 'j1',
        kind: 'install',
        title: 'PHP 8.4.24 kuruluyor',
        status: 'running',
        progress: 0.25,
        message: 'İndiriliyor',
        error: null,
        line: null,
        log: [],
      },
    },
  });
  render(<JobsDrawer open onClose={() => undefined} />);
  expect(screen.getByText('PHP 8.4.24 kuruluyor')).toBeInTheDocument();
  expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '25');
});

test('a failed job shows the error hint and its technical details', () => {
  useJobsStore.setState({
    order: ['j2'],
    jobs: {
      j2: {
        id: 'j2',
        kind: 'install',
        title: 'PHP 8.4.24 kuruluyor',
        status: 'failed',
        progress: 0.4,
        message: 'Dosya doğrulaması başarısız',
        error: {
          kind: 'checksumMismatch',
          message: 'Dosya doğrulaması başarısız',
          hint: 'Manifest güncellenmeli',
          details: 'beklenen abc, bulunan def',
        },
        line: null,
        log: ['İndiriliyor: https://example.test/php.tar.gz'],
      },
    },
  });
  render(<JobsDrawer open onClose={() => undefined} />);
  expect(screen.getByText('İpucu: Manifest güncellenmeli')).toBeInTheDocument();
  expect(screen.getByText('beklenen abc, bulunan def')).toBeInTheDocument();
  expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
});
