import { HashRouter, Route, Routes } from 'react-router';
import { Shell } from './layout/Shell';
import { DashboardPage } from '../features/dashboard/DashboardPage';
import { DnsPage } from '../features/dns/DnsPage';
import { DoctorPage } from '../features/doctor/DoctorPage';
import { LogsPage } from '../features/logs/LogsPage';
import { MysqlPage } from '../features/mysql/MysqlPage';
import { NginxPage } from '../features/nginx/NginxPage';
import { PhpPage } from '../features/php/PhpPage';
import { ServicesPage } from '../features/services/ServicesPage';
import { SettingsPage } from '../features/settings/SettingsPage';
import { SitesPage } from '../features/sites/SitesPage';
import { SslPage } from '../features/ssl/SslPage';

export function AppRouter() {
  return (
    <HashRouter>
      <Routes>
        <Route element={<Shell />}>
          <Route index element={<DashboardPage />} />
          <Route path="services" element={<ServicesPage />} />
          <Route path="php" element={<PhpPage />} />
          <Route path="nginx" element={<NginxPage />} />
          <Route path="mysql" element={<MysqlPage />} />
          <Route path="sites" element={<SitesPage />} />
          <Route path="dns" element={<DnsPage />} />
          <Route path="ssl" element={<SslPage />} />
          <Route path="logs" element={<LogsPage />} />
          <Route path="settings" element={<SettingsPage />} />
          <Route path="doctor" element={<DoctorPage />} />
        </Route>
      </Routes>
    </HashRouter>
  );
}
