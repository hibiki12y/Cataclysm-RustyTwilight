#!/usr/bin/env bash
set -euo pipefail
umask 077

# Compose declares the host publication separately from the container listener.
is_loopback_publish() {
  local octet='(0|[1-9][0-9]?|1[0-9]{2}|2[0-4][0-9]|25[0-5])'
  [[ "$1" == '[::1]' || "$1" == '::1' || "$1" =~ ^127(\.$octet){3}$ ]]
}

if [[ -n "${CRT_PUBLISH_ADDR:-}" ]] && ! is_loopback_publish "$CRT_PUBLISH_ADDR"; then
  if [[ "${CRT_ALLOW_REMOTE_PUBLISH:-0}" != 1 ]]; then
    printf '%s\n' 'Use a loopback CRT_PUBLISH_ADDR. Other addresses require CRT_ALLOW_REMOTE_PUBLISH=1. CRT has no authentication or TLS.' >&2
    exit 2
  fi
fi

if (( $# > 0 )); then
  if [[ "$1" == "crt" ]]; then
    shift
  fi
  exec /usr/local/bin/crt "$@"
fi

CRT_PORT="${CRT_PORT:-8080}"
CRT_BIND="${CRT_BIND:-0.0.0.0}"
CRT_LANG="${CRT_LANG:-ko}"
CRT_MODE="${CRT_MODE:-new}"
CRT_DATA_DIR="${CRT_DATA_DIR:-/opt/crt/data/json}"
CRT_MODS_DIR="${CRT_MODS_DIR:-}"
CRT_SAVE_FILE="${CRT_SAVE_FILE:-/var/lib/crt/campaign.json}"
CRT_AUTOSAVE_FILE="${CRT_AUTOSAVE_FILE:-/var/lib/crt/autosave.json}"

if [[ "${CRT_MODE}" == "lobby" || "${CRT_MODE}" == "guest" ]]; then
  lobby_args=(
    --data-dir "${CRT_DATA_DIR}"
    --lobby "${CRT_BIND}:${CRT_PORT}"
    --lobby-dir "${CRT_LOBBY_DIR:-/var/lib/crt/lobby}"
    --max-users "${CRT_MAX_USERS:-32}"
    --lang "${CRT_LANG}"
  )
  if [[ -n "${CRT_PUBLISH_ADDR:-}" && "$CRT_BIND" == 0.0.0.0 ]]; then
    lobby_args+=(--web-allow-remote)
  fi
  [[ -n "${CRT_MODS_DIR}" ]] && lobby_args+=(--mods-dir "${CRT_MODS_DIR}")
  [[ -n "${CRT_MODS:-}" ]] && lobby_args+=(--mods "${CRT_MODS}")
  [[ -n "${CRT_LUA_MODS:-}" ]] && lobby_args+=(--lua-mods "${CRT_LUA_MODS}")
  [[ -n "${CRT_LOBBY_MOTD:-}" ]] && lobby_args+=(--lobby-motd "${CRT_LOBBY_MOTD}")
  if [[ "${CRT_MODE}" == "guest" ]]; then
    # Reject an empty or malformed public host instead of serving a login
    # screen or silently discarding the proxy's Host / Origin allowlist.
    label='[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?'
    host="${CRT_WEB_ALLOWED_HOSTS:-}"
    if [[ ${#host} -gt 253 || ! "$host" =~ ^($label\.)+[a-zA-Z]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?$ ]]; then
      printf '%s\n' 'Set CRT_PUBLIC_HOST to one DNS name without a scheme, port or path.' >&2
      exit 2
    fi
    lobby_args+=(--lobby-guests)
  fi
  [[ "${CRT_LOBBY_SECURE_COOKIE:-0}" == "1" ]] && lobby_args+=(--lobby-secure-cookie)
  if [[ -n "${CRT_EXTRA_ARGS:-}" ]]; then
    read -r -a extra_args <<< "${CRT_EXTRA_ARGS}"
    if (( ${#extra_args[@]} > 0 )); then
      lobby_args+=("${extra_args[@]}")
    fi
  fi
  exec /usr/local/bin/crt "${lobby_args[@]}"
fi

args=(
  --data-dir "${CRT_DATA_DIR}"
  --web "${CRT_BIND}:${CRT_PORT}"
  --lang "${CRT_LANG}"
  --save "${CRT_SAVE_FILE}"
  --autosave "${CRT_AUTOSAVE_FILE}"
)

# Only the declared Compose bridge needs automatic non-loopback consent.
if [[ -n "${CRT_PUBLISH_ADDR:-}" && "$CRT_BIND" == 0.0.0.0 ]]; then
  args+=(--web-allow-remote)
fi

if [[ -s "${CRT_SAVE_FILE}" && -s "${CRT_AUTOSAVE_FILE}" ]]; then
  if [[ "${CRT_AUTOSAVE_FILE}" -nt "${CRT_SAVE_FILE}" ]]; then
    args+=(--load "${CRT_AUTOSAVE_FILE}")
  else
    args+=(--load "${CRT_SAVE_FILE}")
  fi
  [[ -n "${CRT_MODS_DIR}" ]] && args+=(--mods-dir "${CRT_MODS_DIR}")
  [[ -n "${CRT_LUA_MODS:-}" ]] && args+=(--lua-mods "${CRT_LUA_MODS}")
elif [[ -s "${CRT_SAVE_FILE}" ]]; then
  args+=(--load "${CRT_SAVE_FILE}")
  [[ -n "${CRT_MODS_DIR}" ]] && args+=(--mods-dir "${CRT_MODS_DIR}")
  [[ -n "${CRT_LUA_MODS:-}" ]] && args+=(--lua-mods "${CRT_LUA_MODS}")
elif [[ -s "${CRT_AUTOSAVE_FILE}" ]]; then
  args+=(--load "${CRT_AUTOSAVE_FILE}")
  [[ -n "${CRT_MODS_DIR}" ]] && args+=(--mods-dir "${CRT_MODS_DIR}")
  [[ -n "${CRT_LUA_MODS:-}" ]] && args+=(--lua-mods "${CRT_LUA_MODS}")
else
  case "${CRT_MODE}" in
    tutorial)
      args+=(--tutorial)
      ;;
    new|survival)
      [[ "${CRT_MODE}" == "survival" ]] && args+=(--survival)
      [[ -n "${CRT_MODS_DIR}" ]] && args+=(--mods-dir "${CRT_MODS_DIR}")
      [[ -n "${CRT_SEED:-}" ]] && args+=(--seed "${CRT_SEED}")
      [[ -n "${CRT_MODS:-}" ]] && args+=(--mods "${CRT_MODS}")
      [[ -n "${CRT_LUA_MODS:-}" ]] && args+=(--lua-mods "${CRT_LUA_MODS}")
      ;;
    campaign)
      args+=(--campaign)
      [[ -n "${CRT_MODS_DIR}" ]] && args+=(--mods-dir "${CRT_MODS_DIR}")
      [[ -n "${CRT_SEED:-}" ]] && args+=(--seed "${CRT_SEED}")
      [[ "${CRT_WANDERING_HORDES:-0}" == "1" ]] && args+=(--wandering-hordes)
      [[ "${CRT_RANDOM_NPCS:-0}" == "1" ]] && args+=(--random-npcs)
      [[ -n "${CRT_MODS:-}" ]] && args+=(--mods "${CRT_MODS}")
      [[ -n "${CRT_LUA_MODS:-}" ]] && args+=(--lua-mods "${CRT_LUA_MODS}")
      ;;
    *)
      printf 'unknown CRT_MODE=%s (expected new, lobby, guest, campaign, survival, or tutorial)\n' "${CRT_MODE}" >&2
      exit 2
      ;;
  esac
fi

if [[ -n "${CRT_EXTRA_ARGS:-}" ]]; then
  read -r -a extra_args <<< "${CRT_EXTRA_ARGS}"
  if (( ${#extra_args[@]} > 0 )); then
    args+=("${extra_args[@]}")
  fi
fi

exec /usr/local/bin/crt "${args[@]}"
