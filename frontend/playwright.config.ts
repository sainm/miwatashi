import { defineConfig } from '@playwright/test'
export default defineConfig({
  testDir: './tests', timeout: 25000, reporter: 'list', workers: 2,
  webServer: { command: 'npm run preview -- --host 127.0.0.1 --port 4180 --strictPort', url: 'http://127.0.0.1:4180' },
  use: {
    baseURL: 'http://127.0.0.1:4180',
    viewport: { width: 1440, height: 900 },
    launchOptions: process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : undefined,
  },
})
