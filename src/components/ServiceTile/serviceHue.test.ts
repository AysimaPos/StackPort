import { serviceHue } from './serviceHue';

test('a service keeps one colour whatever its version, and phpMyAdmin belongs to MySQL', () => {
  expect(serviceHue('php-8.4')).toBe('php');
  expect(serviceHue('mysql-8.4')).toBe('mysql');
  expect(serviceHue('phpmyadmin')).toBe('mysql');
  expect(serviceHue('nginx')).toBe('nginx');
  expect(serviceHue('dns')).toBe('dns');
  expect(serviceHue('cacert')).toBe('ssl');
  expect(serviceHue('composer')).toBe('tool');
});
