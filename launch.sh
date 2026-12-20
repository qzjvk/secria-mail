#!/bin/sh
# Start the Secria Mail server if it is not already running, then open the UI.
PORT="${PORT:-8790}"
DIR="$(cd "$(dirname "$0")" && pwd)"

if ! curl -sf "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1; then
  mkdir -p "$HOME/.local/state"
  nohup node "$DIR/server.ts" >>"$HOME/.local/state/secria-mail.log" 2>&1 &
  i=0
  while [ $i -lt 40 ]; do
    curl -sf "http://127.0.0.1:$PORT/api/health" >/dev/null 2>&1 && break
    i=$((i + 1))
    sleep 0.25
  done
fi

xdg-open "http://127.0.0.1:$PORT/"