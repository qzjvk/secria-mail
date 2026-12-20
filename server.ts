// Secria Mail — local multi-account mail client server.
// Speaks to Secria's REST API through src/secria-client.ts (E2E decryption happens here,
// locally); the browser UI is a static single-page app served from public/.
import { createServer } from 'node:http'
import { readFile, mkdir, chmod } from 'node:fs/promises'
import { existsSync } from 'node:fs'
import path from 'node:path'
import { homedir } from 'node:os'
import { fileURLToPath } from 'node:url'
import { SecriaClient } from './src/secria-client.ts'

const PORT = Number(process.env.PORT ?? 8790)
const HOST = '127.0.0.1'
const ROOT = path.dirname(fileURLToPath(import.meta.url))
const PUB = path.join(ROOT, 'public')
const CFG_DIR = process.env.SECRIA_MAIL_CONFIG ?? path.join(homedir(), '.config', 'secria-mail')
const ACCOUNTS_FILE = path.join(CFG_DIR, 'accounts.json')

interface Account { email: string; password: string }
const clients = new Map<string, SecriaClient>()
const status = new Map<string, { state: 'ok' | 'error'; error?: string }>()

// ---------------------------------------------------------------- account store

async function loadAccounts(): Promise<Account[]> {
  if (!existsSync(ACCOUNTS_FILE)) return []
  try {
    const raw = JSON.parse(await readFile(ACCOUNTS_FILE, 'utf8'))
    return Array.isArray(raw) ? raw.filter((a) => a && a.email && a.password) : []
  } catch {
    return []
  }
}

async function saveAccounts(list: Account[]): Promise<void> {
  await mkdir(CFG_DIR, { recursive: true })
  await chmod(CFG_DIR, 0o700).catch(() => {})
  const fs = await import('node:fs/promises')
  await fs.writeFile(ACCOUNTS_FILE, JSON.stringify(list, null, 2))
  await chmod(ACCOUNTS_FILE, 0o600)
}

function getClient(email: string): SecriaClient | undefined {
  return clients.get(email.toLowerCase())
}

async function withClient<T>(email: string, fn: (c: SecriaClient) => Promise<T>): Promise<T> {
  const key = email.toLowerCase()
  let client = clients.get(key)
  if (!client) {
    const accounts = await loadAccounts()
    const acct = accounts.find((a) => a.email.toLowerCase() === key)
    if (!acct) throw new Error(`unknown account: ${email}`)
    client = new SecriaClient({ email: acct.email, password: acct.password })
    clients.set(key, client)
  }
  try {
    const out = await fn(client)
    status.set(key, { state: 'ok' })
    return out
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err)
    // A dead session is worth one fresh login attempt.
    if (/session expired/i.test(msg)) {
      clients.delete(key)
      const retry = new SecriaClient({ email, password: (await loadAccounts()).find((a) => a.email.toLowerCase() === key)?.password ?? '' })
      clients.set(key, retry)
      const out = await fn(retry)
      status.set(key, { state: 'ok' })
      return out
    }
    status.set(key, { state: 'error', error: msg })
    throw err
  }
}

// ---------------------------------------------------------------- helpers

const json = (res: any, code: number, body: unknown) => {
  res.writeHead(code, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' })
  res.end(JSON.stringify(body))
}

async function readBody(req: any): Promise<any> {
  const chunks: Buffer[] = []
  for await (const c of req) chunks.push(c)
  if (!chunks.length) return {}
  try {
    return JSON.parse(Buffer.concat(chunks).toString('utf8'))
  } catch {
    throw new Error('invalid JSON body')
  }
}

const toArray = (v: unknown): string[] =>
  Array.isArray(v) ? v.map(String).map((s) => s.trim()).filter(Boolean)
    : typeof v === 'string' ? v.split(',').map((s) => s.trim()).filter(Boolean)
      : []

const MIME: Record<string, string> = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8', '.svg': 'image/svg+xml', '.png': 'image/png',
  '.ico': 'image/x-icon', '.json': 'application/json', '.woff2': 'font/woff2',
}

// ---------------------------------------------------------------- server

const server = createServer(async (req, res) => {
  const url = new URL(req.url ?? '/', `http://${req.headers.host ?? 'localhost'}`)
  const p = url.pathname
  try {
    // ---- API
    if (p === '/api/health') {
      return json(res, 200, { ok: true, app: 'secria-mail', accounts: (await loadAccounts()).length })
    }
    if (p === '/api/accounts' && req.method === 'GET') {
      const accounts = await loadAccounts()
      return json(res, 200, accounts.map((a) => ({ email: a.email, ...(status.get(a.email.toLowerCase()) ?? { state: 'ok' }) })))
    }
    if (p === '/api/accounts' && req.method === 'POST') {
      const body = await readBody(req)
      const email = String(body.email ?? '').trim().toLowerCase()
      const password = String(body.password ?? '')
      if (!email || !password) return json(res, 400, { error: 'email and password are required' })
      const accounts = await loadAccounts()
      if (accounts.some((a) => a.email.toLowerCase() === email)) return json(res, 409, { error: 'account already exists' })
      const client = new SecriaClient({ email, password })
      await client.login()
      const me = await client.getMe()
      await saveAccounts([...accounts, { email, password }])
      clients.set(email, client)
      status.set(email, { state: 'ok' })
      return json(res, 200, { ok: true, email, me })
    }
    const mDel = p.match(/^\/api\/accounts\/([^/]+)$/)
    if (mDel && req.method === 'DELETE') {
      const email = decodeURIComponent(mDel[1]).toLowerCase()
      const accounts = await loadAccounts()
      await saveAccounts(accounts.filter((a) => a.email.toLowerCase() !== email))
      clients.delete(email)
      status.delete(email)
      return json(res, 200, { ok: true })
    }
    const mMail = p.match(/^\/api\/mail\/([^/]+)\/(me|messages|thread|send)$/)
    if (mMail) {
      const email = decodeURIComponent(mMail[1])
      const what = mMail[2]
      if (what === 'me' && req.method === 'GET') return json(res, 200, await withClient(email, (c) => c.getMe()))
      if (what === 'messages' && req.method === 'GET') {
        const folder = url.searchParams.get('folder') ?? 'inbox'
        const query = url.searchParams.get('query') ?? undefined
        const limit = Number(url.searchParams.get('limit') ?? 50)
        return json(res, 200, await withClient(email, (c) => c.listMessages({ folder: folder as any, query, limit })))
      }
      if (what === 'thread' && req.method === 'GET') {
        const messageId = url.searchParams.get('messageId') ?? ''
        const limit = Number(url.searchParams.get('limit') ?? 20)
        if (!messageId) return json(res, 400, { error: 'messageId is required' })
        return json(res, 200, await withClient(email, (c) => c.readThread(messageId, limit)))
      }
      if (what === 'send' && req.method === 'POST') {
        const body = await readBody(req)
        const to = toArray(body.to)
        const subject = String(body.subject ?? '')
        const msgBody = String(body.body ?? '')
        if (!to.length) return json(res, 400, { error: 'at least one recipient is required' })
        const out = await withClient(email, (c) => c.sendMessage({ to, subject, body: msgBody, cc: toArray(body.cc) }))
        return json(res, 200, out)
      }
    }
    if (p.startsWith('/api/')) return json(res, 404, { error: 'not found' })

    // ---- static
    let file = p === '/' ? '/index.html' : p
    const resolved = path.resolve(PUB, '.' + file)
    if (!resolved.startsWith(PUB)) return json(res, 403, { error: 'forbidden' })
    const data = await readFile(resolved).catch(() => null)
    if (data === null) {
      const index = await readFile(path.join(PUB, 'index.html')).catch(() => null)
      if (index === null) return json(res, 404, { error: 'not found' })
      res.writeHead(200, { 'Content-Type': MIME['.html'] })
      return res.end(index)
    }
    res.writeHead(200, { 'Content-Type': MIME[path.extname(resolved)] ?? 'application/octet-stream' })
    res.end(data)
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err)
    if (!res.headersSent) json(res, 500, { error: msg })
    else res.end()
  }
})

server.listen(PORT, HOST, () => {
  console.log(`secria-mail listening on http://${HOST}:${PORT}`)
})