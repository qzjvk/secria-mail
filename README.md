# Secria Mail

A local, multi-account mail client for [Secria](https://secria.me) — the zero-access,
end-to-end-encrypted mail service. It speaks Secria's own REST API (the same one the
web app uses) and decrypts your mail **locally** with Secria's published
[`@secria/crypto`](https://github.com/Secria/secria-crypto) package, exactly like the
[secria-email-mcp](https://github.com/qzjvk/secria-email-mcp) server does — no scraping,
no plaintext on Secria's side.

## Run

```sh
./launch.sh            # starts the server on 127.0.0.1:8790 and opens the UI
```

or manually: `node server.ts` (Node ≥ 24 runs the TypeScript directly; no build step).
The "Secria Mail" desktop entry runs `launch.sh` for you.

## Add accounts

Open the UI, click **+ Add account**, enter a Secria email + password. The client signs
in, derives your login hash and vault key locally, unwraps your private key set, and
stores the credentials in `~/.config/secria-mail/accounts.json` (mode `600`, on this
machine only). Add as many accounts as you like; switch between them in the sidebar,
each with its own folders, search and compose identity.

## What works (v0.1)

- Multiple accounts, per-account session + key handling, session-expiry re-login
- Folders: inbox, sent, drafts, archive, trash, starred, all
- Server-side search, message list with decrypted snippets, unread markers
- Thread reading (all decrypted messages in a thread)
- Compose and send (plain text; cc supported), sent from any configured account

## What does not (yet)

- Attachments, HTML mail, drafts editing, star/flag/archive actions, push updates
  (the underlying Secria API surface used here is the same one the MCP exposes)
- It relies on Secria's **undocumented** web-app API; if logins or reads start failing
  after a Secria update, that is the first place to look.

## Layout

```
server.ts            HTTP server: account store, per-account SecriaClient, REST API, static UI
src/secria-client.ts Secria REST API client + local E2E decryption (from secria-email-mcp)
public/              dependency-free single-page UI (vanilla JS)
launch.sh            start-if-needed + open browser
vendor/              @secria/crypto tarball
```

## Security notes

- The server binds `127.0.0.1` only; nothing is exposed to the network.
- Passwords are stored in plaintext in a `600`-mode file on your machine (same tradeoff
  as the MCP's `.env`); keys are derived from them locally at login.
- Mail is decrypted in this server process — same trust model as the MCP server, one
  level smaller. Sending to a non-Secria address sends a plaintext copy via Secria's
  mail server, as everywhere.