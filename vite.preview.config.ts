import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  root: '.superpowers/ui-preview',
  plugins: [react()],
  clearScreen: false,
  server: { port: 1421, strictPort: true },
  css: { modules: { localsConvention: 'camelCaseOnly' } },
});
