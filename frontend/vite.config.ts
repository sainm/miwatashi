import { defineConfig } from 'vite'

export default defineConfig(({ mode }) => {
  if (mode === 'app') {
    return {
      server: {
        host: '127.0.0.1',
        port: 4319,
        strictPort: true,
        proxy: { '/api': { target: 'http://127.0.0.1:4320' } },
      },
    }
  }

  return {
    server: mode === 'poc' ? {
      host: '127.0.0.1',
      port: 4317,
      strictPort: true,
      proxy: { '/poc': { target: 'http://127.0.0.1:4318' } },
    } : undefined,
  }
})
