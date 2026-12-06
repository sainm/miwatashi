import assert from 'node:assert/strict'
import { mkdir, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { join } from 'node:path'

const token = 'miwatashi-synthetic-not-a-credential'
const cases = ['miwa-runtime-match', 'miwa-runtime-invalid', 'miwa-runtime-provider-failure']
const model = 'gpt-5.2'

function streamResult(result, index) {
  const item = { id: `miwa_message_${index}`, type: 'message', status: 'completed', role: 'assistant',
    content: [{ type: 'output_text', text: JSON.stringify(result), annotations: [] }] }
  const response = { id: `miwa_response_${index}`, object: 'response', model, created_at: 1_700_000_000,
    status: 'completed', output: [item], parallel_tool_calls: false,
    usage: { input_tokens: 10, output_tokens: 10, total_tokens: 20,
      input_tokens_details: { cached_tokens: 0 }, output_tokens_details: { reasoning_tokens: 0 } } }
  const events = [
    { type: 'response.created', response: { ...response, status: 'in_progress', output: [] } },
    { type: 'response.output_item.added', output_index: 0, item: { ...item, status: 'in_progress', content: [] } },
    { type: 'response.output_item.done', output_index: 0, item },
    { type: 'response.completed', response },
  ]
  return events.map((event, sequence_number) => `event: ${event.type}\ndata: ${JSON.stringify({ ...event, sequence_number })}\n\n`).join('')
}

export async function startCodexResponsesFixture(baseDir) {
  const dirs = Object.fromEntries(['codex', 'home', 'run', 'work'].map(name => [name, join(baseDir, name)]))
  for (const path of Object.values(dirs)) await mkdir(path, { mode: 0o700 })
  const requests = new Set()
  const errors = []
  const server = createServer(async (req, res) => {
    if (req.method !== 'POST' || req.url !== '/v1/responses') {
      res.writeHead(404).end()
      return
    }
    try {
      const chunks = []
      let size = 0
      for await (const chunk of req) {
        size += chunk.length
        if (size > 512 * 1024) throw new Error('Unexpected Responses request size')
        chunks.push(chunk)
      }
      const body = JSON.parse(Buffer.concat(chunks))
      if (body.previous_response_id) throw new Error('Unexpected previous_response_id')
      if (req.headers.authorization !== `Bearer ${token}`) throw new Error('Unexpected authorization header')
      if (body.model !== model || body.stream !== true || body.text?.format?.type !== 'json_schema'
        || !body.text.format.strict || !body.text.format.schema?.properties?.findings) {
        throw new Error('Expected a streamed structured investigation request')
      }
      // The real CLI may advertise non-shell built-ins. This fixture never returns tool calls.
      const toolNames = (body.tools ?? []).map(tool => tool.name ?? tool.type)
      if (toolNames.some(name => !['update_plan', 'request_user_input', 'apply_patch', 'view_image'].includes(name))) {
        throw new Error('Unexpected tool in the actual CLI request')
      }
      const content = body.input?.filter(item => item.role === 'user').flatMap(item => item.content ?? [])
        .map(item => item.text ?? '').join('\n') ?? ''
      const scenario = cases.find(name => content.includes(`件名: ${name}\n`))
      if (!scenario) throw new Error('Expected a known synthetic Run')
      if (requests.has(scenario)) throw new Error('Unexpected duplicate model request')
      requests.add(scenario)
      const quotes = content.split('\n').filter(line => line.startsWith('{') && line.includes('"snapshotKey"')
        && line.includes('"contentHash"')).map(line => JSON.parse(line))
      const quote = quotes.find(item => item.locator === 'screen.jsp:1')
      if (quotes.length !== 3 || !quote || quote.sourceId >= 0 || quote.snapshotKey !== 'synthetic-complete'
        || !/^[a-f0-9]{64}$/.test(quote.contentHash)) throw new Error('Expected verified, pinned Snapshot citations')
      if (scenario === 'miwa-runtime-provider-failure') {
        res.writeHead(403, { 'content-type': 'application/json' })
          .end(JSON.stringify({ error: { message: 'Synthetic provider rejection', type: 'permissions' } }))
        return
      }
      const valid = scenario === 'miwa-runtime-match'
      const result = { resultKind: 'findings_proposed', evidence: [], openQuestions: [],
        findings: [{ target: { kind: 'technical_asset', label: '合成入力チェック' }, impactState: 'unknown',
          rationale: '合成出典を照合した。実業務への影響は未確認。',
          openQuestions: [], evidence: [{ sourceId: quote.sourceId, line: valid ? 1 : 2 }] }] }
      res.writeHead(200, { 'content-type': 'text/event-stream' }).end(streamResult(result, requests.size))
    } catch (error) {
      errors.push(error.message)
      res.writeHead(422, { 'content-type': 'application/json' })
        .end(JSON.stringify({ error: { message: 'Synthetic Responses contract rejected' } }))
    }
  })
  server.requestTimeout = 10_000
  await new Promise((resolve, reject) => {
    server.once('error', reject)
    server.listen(0, '127.0.0.1', resolve)
  })
  try {
    await writeFile(join(dirs.codex, 'config.toml'), `model = "${model}"
model_provider = "miwatashi_fixture"
cli_auth_credentials_store = "file"
check_for_update_on_startup = false
[model_providers.miwatashi_fixture]
name = "Miwatashi loopback Responses fixture"
base_url = "http://127.0.0.1:${server.address().port}/v1"
wire_api = "responses"
env_key = "MIWATASHI_TEST_ONLY_TOKEN"
requires_openai_auth = false
request_max_retries = 0
stream_max_retries = 0
[analytics]
enabled = false
[feedback]
enabled = false
`, { mode: 0o600 })
  } catch (error) {
    server.close()
    throw error
  }
  return {
    env: { HOME: dirs.home, USERPROFILE: dirs.home, XDG_CONFIG_HOME: dirs.home, XDG_DATA_HOME: dirs.home,
      XDG_RUNTIME_DIR: dirs.run, TMPDIR: dirs.work, MIWATASHI_CODEX_HOME: dirs.codex,
      MIWATASHI_CODEX_MODEL: model, MIWATASHI_TEST_ONLY_TOKEN: token },
    assertRequests() {
      assert.deepEqual(errors, [])
      assert.deepEqual([...requests].sort(), [...cases].sort())
    },
    close: () => new Promise(resolve => { server.close(resolve); server.closeAllConnections() }),
  }
}
