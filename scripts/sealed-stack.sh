#!/usr/bin/env bash
# The whole Sealed stack on one machine, detached from the terminal that starts it:
# RPC door, node, rounds oracle, collector, the public tunnel, and a watcher that keeps the
# site pointed at the tunnel. Each one is started again if it exits. Devnet only; keys and
# state live in ~/.vineland/devnet/sealed.
#
#   scripts/sealed-stack.sh start     # start what is not running
#   scripts/sealed-stack.sh status    # what is up, the node's health, the tunnel, what the site points at
#   scripts/sealed-stack.sh publish   # copy app/dist to the site folder and deploy it, pointed at the tunnel
#   scripts/sealed-stack.sh stop      # stop everything this script started
#
# The site reads the node's address from /node.json. A quick tunnel gets a new address every
# time it starts, so the watcher deploys node.json again whenever the address changes. It
# deploys to the Vercel project linked in $SITE/.vercel, with the Vercel login of whoever ran
# `start`. Start with REPUBLISH=0 to leave that to `publish` by hand.
#
# It survives the terminal closing. It does not survive a reboot, a sleeping laptop or a
# lost connection: after any of those, `start` again.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
STATE="${VINELAND_STATE:-$HOME/.vineland/devnet/sealed}"
RUN="$STATE/run"
SITE="${SITE:-$STATE/site}"
PORT="${PORT:-8799}"
RPC_PORT="${RPC_PORT:-8898}"
CLOUDFLARED="${CLOUDFLARED:-$HOME/.vineland/bin/cloudflared}"
VERCEL="${VERCEL:-pnpm dlx vercel@68.7.0}"
NAMES="rpc-proxy node oracle autocollect tunnel republish"
mkdir -p "$RUN"

alive() { [ -f "$RUN/$1.pid" ] && kill -0 "$(cat "$RUN/$1.pid")" 2>/dev/null; }

# keep <name> <dir> <command...>: run the command in <dir>, again whenever it exits.
keep() {
  local name=$1 dir=$2
  shift 2
  if alive "$name"; then
    echo "$name: already running"
    return
  fi
  (
    cd "$dir"
    setsid nohup bash -c 'while :; do "$@"; echo "exited with $?, starting again in 3 s"; sleep 3; done' keep "$@" >> "$STATE/$name.out" 2>&1 &
    echo $! > "$RUN/$name.pid"
  )
  echo "$name: started"
}

# The address the tunnel has now: the last one it printed.
tunnel_url() { grep -ao 'https://[a-z0-9-]*\.trycloudflare\.com' "$STATE/tunnel.out" 2>/dev/null | tail -1 || true; }
# The address the site folder points at.
site_url() { sed -n 's/.*"url":"\([^"]*\)".*/\1/p' "$SITE/node.json" 2>/dev/null || true; }

# publish [--address-only]: the site folder, pointed at the tunnel, goes to Vercel.
publish() {
  local url
  url="$(tunnel_url)"
  [ -n "$url" ] || { echo "publish: the tunnel has no address yet" >&2; return 1; }
  # Only an address the node answers on.
  curl -fsS -m 10 "$url/api/health" > /dev/null || { echo "publish: $url does not answer yet" >&2; return 1; }
  [ -f "$SITE/.vercel/project.json" ] || { echo "publish: $SITE is not linked to a Vercel project (run 'vercel link' in it once)" >&2; return 1; }
  if [ "${1:-}" != "--address-only" ] && [ -d "$ROOT/app/dist" ]; then cp -r "$ROOT/app/dist/." "$SITE/"; fi
  printf '{"url":"%s"}\n' "$url" > "$SITE/node.json"
  if ! (cd "$SITE" && $VERCEL deploy --prod --yes) > "$STATE/publish.out" 2>&1; then
    echo "publish: the deploy failed, see $STATE/publish.out" >&2
    return 1
  fi
  echo "$(date -u +%FT%TZ) published: the site points at $url"
}

case "${1:-status}" in
  start)
    [ -x "$CLOUDFLARED" ] || { echo "no cloudflared at $CLOUDFLARED (set CLOUDFLARED=/path/to/cloudflared)" >&2; exit 1; }
    keep rpc-proxy "$ROOT/bot" env PORT="$RPC_PORT" node rpc-proxy.mjs
    sleep 1
    export VINELAND_RPC="http://127.0.0.1:$RPC_PORT" VINELAND_CLUSTER_STAMP=1
    keep node "$ROOT/client" ./target/debug/vsm-node --bind "127.0.0.1:$PORT" --setups-per-hour 60 --setups-per-client 12
    keep oracle "$ROOT/client" ./target/debug/vsm oracle --round 120 --reveal 40 --assets SOL --seed 1 --on-demand 60 --warmup 60 --gap 60 --tick 8
    keep autocollect "$ROOT/bot" node autocollect.mjs
    keep tunnel "$ROOT" "$CLOUDFLARED" tunnel --no-autoupdate --url "http://127.0.0.1:$PORT"
    if [ "${REPUBLISH:-1}" = 1 ]; then keep republish "$ROOT" "$0" watch; fi
    ;;
  watch)
    # Whenever the tunnel's address is not the one the site points at, deploy node.json again.
    while :; do
      now="$(tunnel_url)"
      if [ -n "$now" ] && [ "$now" != "$(site_url)" ]; then publish --address-only || true; fi
      sleep 20
    done
    ;;
  publish)
    publish
    ;;
  stop)
    for name in $NAMES; do
      if alive "$name"; then
        # the keeper is its own session leader: the group takes the keeper and what it runs
        kill -TERM -- "-$(cat "$RUN/$name.pid")" 2>/dev/null || kill -TERM "$(cat "$RUN/$name.pid")" 2>/dev/null || true
        echo "$name: stopped"
      fi
      rm -f "$RUN/$name.pid"
    done
    ;;
  status)
    for name in $NAMES; do
      if alive "$name"; then echo "$name: up"; else echo "$name: down"; fi
    done
    echo "health: $(curl -s -m 5 "http://127.0.0.1:$PORT/api/health" || echo "no answer")"
    echo "tunnel: $(tunnel_url)"
    echo "site folder points at: $(site_url)"
    ;;
  *)
    echo "usage: $0 start|stop|status|publish" >&2
    exit 2
    ;;
esac
