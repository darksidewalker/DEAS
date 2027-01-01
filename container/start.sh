#!/bin/sh
# Starts deas-server in a container (docs/SERVER.md). Settings come from the environment:
#   DEAS_PUBLIC_ORIGIN  https:// address in the browser; on RunPod it is found out
#   DEAS_TLS_CERT, DEAS_TLS_KEY  PEM files when DEAS itself does HTTPS instead of a proxy
#   DEAS_PASSWORD       at least 12 characters; without it the first start shows one
#   HF_TOKEN, CIVITAI_TOKEN, GITHUB_TOKEN  API keys; or files huggingface, civitai, github
#                       in /run/secrets, which win
#   DEAS_DATA           default /data; on RunPod the volume at /workspace
#   DEAS_FOLDERS        further approved folders, separated by colons
# Arguments are passed on to deas-server.
set -eu
port=8791

if [ -z "${DEAS_PUBLIC_ORIGIN:-}" ] && [ -n "${RUNPOD_POD_ID:-}" ]; then
  DEAS_PUBLIC_ORIGIN="https://${RUNPOD_POD_ID}-${port}.proxy.runpod.net"
fi
origin=${DEAS_PUBLIC_ORIGIN:-}

if [ "${1:-}" = health ]; then
  scheme=http
  [ -z "${DEAS_TLS_CERT:-}" ] || scheme=https
  # -k: the certificate names the public host, not this address.
  host=${origin#https://}
  exec curl -fsSk -o /dev/null -H "Host: ${host:-localhost}" "$scheme://127.0.0.1:$port/health"
fi

data=${DEAS_DATA:-}
if [ -z "$data" ]; then
  if [ -n "${RUNPOD_POD_ID:-}" ] && [ -d /workspace ]; then data=/workspace/deas; else data=/data; fi
fi

if [ "$(id -u)" = 0 ]; then
  mkdir -p "$data"
  # Everything on it, but only once: a volume may hold terabytes.
  if [ "$(stat -c %u "$data")" != 1000 ]; then chown -R deas:deas "$data"; fi
  exec setpriv --reuid=deas --regid=deas --init-groups --inh-caps=-all --bounding-set=-all --no-new-privs "$0" "$@"
fi

# Whatever runs as a node of ComfyUI inherits the environment. A key to the hosting account is
# none of its business.
unset RUNPOD_API_KEY

export HOME="$data/home"
mkdir -p "$HOME"

old=$IFS; IFS=:; set -f
for folder in ${DEAS_FOLDERS:-}; do
  [ -z "$folder" ] || set -- --folder "$folder" "$@"
done
IFS=$old; set +f

# API keys go into files only this user can read, outside the volume, and out of the environment.
# A fixed place: a restart must not leave the keys of the run before behind.
keys=/tmp/deas-keys
rm -rf "$keys"; mkdir -m 700 "$keys"
key() {
  if [ -r "/run/secrets/$1" ]; then (umask 077; cat "/run/secrets/$1" > "$keys/$1")
  elif [ -n "$2" ]; then (umask 077; printf %s "$2" > "$keys/$1"); fi
}
key huggingface "${HF_TOKEN:-}"
key civitai "${CIVITAI_TOKEN:-}"
key github "${GITHUB_TOKEN:-}"
unset HF_TOKEN CIVITAI_TOKEN GITHUB_TOKEN
set -- --secrets "$keys" "$@"
if [ -n "${DEAS_TLS_CERT:-}" ]; then
  set -- --listen "0.0.0.0:$port" --public-origin "$origin" --tls-cert "$DEAS_TLS_CERT" --tls-key "${DEAS_TLS_KEY:-}" "$@"
elif [ -n "$origin" ]; then
  set -- --listen "0.0.0.0:$port" --public-origin "$origin" --behind-proxy "$@"
else
  echo "No DEAS_PUBLIC_ORIGIN: DEAS answers only inside this container's network (127.0.0.1:$port)."
  echo "On your own machine start it with --network host, or see docs/SERVER.md for HTTPS."
fi
exec /opt/deas/deas-server --data "$data" --web /opt/deas/web "$@"
