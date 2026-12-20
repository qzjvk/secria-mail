const $ = (s) => document.querySelector(s)
const FOLDERS = ['inbox', 'sent', 'drafts', 'archive', 'trash', 'starred', 'all']
const state = { accounts: [], active: null, folder: 'inbox', messages: [], query: '', loading: false }

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]))

async function api(path, opts) {
  const r = await fetch(path, opts)
  const body = await r.json().catch(() => ({}))
  if (!r.ok) throw new Error(body.error || `HTTP ${r.status}`)
  return body
}

let toastTimer
function toast(msg, err) {
  const t = $('#toast')
  t.textContent = msg
  t.className = err ? 'show err' : 'show'
  clearTimeout(toastTimer)
  toastTimer = setTimeout(() => { t.className = '' }, err ? 6000 : 3000)
}

function setStatus(msg, err) {
  const s = $('#status')
  s.textContent = msg || ''
  s.className = 'status' + (err ? ' err' : '')
}

const fmtDate = (d) => {
  if (!d) return ''
  const t = new Date(d)
  return isNaN(t) ? String(d) : t.toLocaleString(undefined, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' })
}

// ---------------------------------------------------------------- rendering

function renderAccounts() {
  $('#accounts').innerHTML = state.accounts.map((a) => `
    <div class="acct ${a.email === state.active ? 'active' : ''}" data-email="${esc(a.email)}">
      <span class="dot ${a.state === 'error' ? 'error' : ''}" title="${esc(a.error || 'ok')}"></span>
      <span class="mail">${esc(a.email)}</span>
      <button class="del" data-del="${esc(a.email)}" title="Remove account">×</button>
    </div>`).join('') || '<div style="color:var(--dim);padding:6px 8px;font-size:12px">No accounts yet</div>'
}

function renderFolders() {
  $('#folders').innerHTML = FOLDERS.map((f) =>
    `<button class="folder ${f === state.folder ? 'active' : ''}" data-folder="${f}">${f[0].toUpperCase() + f.slice(1)}</button>`).join('')
}

function renderMessages() {
  const box = $('#messages')
  if (!state.active) {
    box.innerHTML = '<div style="padding:24px;color:var(--dim)">Add a Secria account to get started.</div>'
    return
  }
  if (!state.messages.length) {
    box.innerHTML = `<div style="padding:24px;color:var(--dim)">${state.loading ? 'Loading…' : 'No messages.'}</div>`
    return
  }
  box.innerHTML = state.messages.map((m, i) => `
    <div class="msg ${m.unread ? 'unread' : ''}" data-i="${i}">
      <div class="top"><span class="from">${esc(m.from || '(unknown)')}</span><span class="date">${esc(fmtDate(m.date))}</span></div>
      <div class="subj">${esc(m.subject || '(no subject)')}</div>
      <div class="snip">${esc((m.body || '').slice(0, 90).replace(/\s+/g, ' '))}</div>
    </div>`).join('')
}

function renderReader(thread) {
  const box = $('#reader-inner')
  if (!thread.length) {
    box.className = 'empty'
    box.textContent = 'Select a message to read it.'
    return
  }
  box.className = ''
  const last = thread[thread.length - 1]
  box.innerHTML = `<div class="rhead"><h2>${esc(last.subject || '(no subject)')}</h2>
      <div class="meta">${esc(last.from || '')}${last.to ? ' → ' + esc(Array.isArray(last.to) ? last.to.join(', ') : last.to) : ''} · ${esc(fmtDate(last.date))}</div></div>` +
    thread.map((m) => `<div class="rmsg">
      <div class="rmeta"><strong>${esc(m.from || '(unknown)')}</strong> · ${esc(fmtDate(m.date))}${m.flags && m.flags.decryptError ? ' · <span style="color:var(--err)">decrypt error</span>' : ''}</div>
      <pre>${esc(m.body || '(empty)')}</pre></div>`).join('')
}

// ---------------------------------------------------------------- data

async function loadAccounts(keepActive) {
  state.accounts = await api('/api/accounts')
  if (!keepActive || !state.accounts.some((a) => a.email === state.active)) {
    state.active = state.accounts[0]?.email ?? null
  }
  renderAccounts()
  renderFolders()
}

async function loadMessages() {
  if (!state.active) { state.messages = []; renderMessages(); return }
  state.loading = true
  renderMessages()
  setStatus('Loading…')
  try {
    const q = new URLSearchParams({ folder: state.folder, limit: '50' })
    if (state.query) q.set('query', state.query)
    state.messages = await api(`/api/mail/${encodeURIComponent(state.active)}/messages?${q}`)
    setStatus(state.messages.length ? `${state.messages.length} message(s) in ${state.folder}` : '')
  } catch (err) {
    state.messages = []
    setStatus(err.message, true)
    await loadAccounts(true)
  }
  state.loading = false
  renderMessages()
}

async function openThread(i) {
  const m = state.messages[i]
  if (!m) return
  document.querySelectorAll('.msg').forEach((el, j) => el.classList.toggle('active', j === i))
  m.unread = false
  renderMessages()
  try {
    const thread = await api(`/api/mail/${encodeURIComponent(state.active)}/thread?messageId=${encodeURIComponent(m.messageId || m.id)}`)
    renderReader(Array.isArray(thread) ? thread : [thread])
  } catch (err) {
    renderReader([m])
    toast(err.message, true)
  }
}

// ---------------------------------------------------------------- events

document.addEventListener('click', async (ev) => {
  const t = ev.target
  const acct = t.closest('.acct')
  const del = t.closest('[data-del]')
  const fol = t.closest('[data-folder]')
  const msg = t.closest('.msg')
  if (del) {
    ev.stopPropagation()
    const email = del.dataset.del
    if (!confirm(`Remove ${email}?`)) return
    await api(`/api/accounts/${encodeURIComponent(email)}`, { method: 'DELETE' })
    toast(`Removed ${email}`)
    await loadAccounts(false)
    renderFolders()
    return loadMessages()
  }
  if (acct) {
    state.active = acct.dataset.email
    renderAccounts()
    return loadMessages()
  }
  if (fol) {
    state.folder = fol.dataset.folder
    renderFolders()
    return loadMessages()
  }
  if (msg) return openThread(Number(msg.dataset.i))
})

$('#search').addEventListener('keydown', (ev) => {
  if (ev.key === 'Enter') { state.query = ev.target.value.trim(); loadMessages() }
})
$('#refresh').addEventListener('click', () => loadMessages())

// add account
$('#add-account').addEventListener('click', () => {
  $('#account-form').reset()
  $('#account-error').textContent = ''
  $('#account-modal').showModal()
})
$('#account-form').addEventListener('submit', async (ev) => {
  if ($('#account-save').value !== 'ok') return
  ev.preventDefault()
  const f = new FormData(ev.target)
  try {
    const r = await api('/api/accounts', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ email: f.get('email'), password: f.get('password') }) })
    $('#account-modal').close()
    toast(`Signed in as ${r.email}`)
    await loadAccounts(false)
    state.active = r.email
    renderAccounts()
    loadMessages()
  } catch (err) {
    $('#account-error').textContent = err.message
  }
})

// compose
$('#compose').addEventListener('click', () => {
  $('#compose-form').reset()
  $('#compose-error').textContent = ''
  $('#compose-from').innerHTML = state.accounts.map((a) => `<option ${a.email === state.active ? 'selected' : ''}>${esc(a.email)}</option>`).join('')
  $('#compose-modal').showModal()
})
$('#compose-form').addEventListener('submit', async (ev) => {
  if ($('#send').value !== 'ok') return
  ev.preventDefault()
  const f = new FormData(ev.target)
  const to = String(f.get('to')).trim()
  if (!confirm(`Send from ${$('#compose-from').value} to ${to}?`)) return
  try {
    await api(`/api/mail/${encodeURIComponent($('#compose-from').value)}/send`, {
      method: 'POST', headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ to, cc: f.get('cc'), subject: f.get('subject'), body: f.get('body') }),
    })
    $('#compose-modal').close()
    toast('Message sent')
    if (state.folder === 'sent' || state.folder === 'all') loadMessages()
  } catch (err) {
    $('#compose-error').textContent = err.message
  }
})

loadAccounts(false).then(() => { renderFolders(); loadMessages() })