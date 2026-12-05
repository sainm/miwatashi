import { spawn } from 'node:child_process'
import { createServer } from 'vite'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../frontend/', import.meta.url))
const backend = fileURLToPath(new URL('../backend/', import.meta.url))
const api = spawn('cargo', ['run', '--locked'], {
  cwd: backend,
  stdio: 'inherit',
})
let frontend
let stopping = false
const deadline = Date.now() + 300_000

function stop(exitCode) {
  if (stopping) return
  stopping = true
  process.exitCode = exitCode
  api.kill()
  void frontend?.close()
}

process.on('SIGINT', () => stop(0))
process.on('SIGTERM', () => stop(0))
api.once('error', error => {
  console.error(`Could not start Cargo: ${error.message}`)
  stop(1)
})
api.once('exit', (code, signal) => {
  if (stopping) return
  console.error(`Investigation API stopped (${code ?? signal}).`)
  stop(1)
})

async function waitForApi() {
  while (!stopping && Date.now() < deadline) {
    try {
      const response = await fetch('http://127.0.0.1:4320/api/health', { signal: AbortSignal.timeout(900) })
      if (response.ok && (await response.json()).service === 'miwatashi-api') return true
    } catch {
      // Cargo may still be compiling on the first launch.
    }
    await new Promise(resolve => setTimeout(resolve, 350))
  }
  return false
}

try {
  frontend = await createServer({ root, mode: 'app' })
  if (!await waitForApi()) {
    if (!stopping) console.error('Investigation API did not become ready.')
    stop(1)
  } else if (!stopping) {
    await frontend.listen()
    frontend.printUrls()
  }
} catch (error) {
  console.error(error)
  stop(1)
} finally {
  if (stopping) await frontend?.close()
}
