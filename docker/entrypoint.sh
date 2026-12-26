#!/usr/bin/env bash
set -euo pipefail

if (( $# > 0 )); then
  if [[ "$1" == "crt" ]]; then
    shift
  fi
  exec /usr/local/bin/crt "$@"
fi

CRT_PORT="${CRT_PORT:-8080}"
CRT_BIND="${CRT_BIND:-0.0.0.0}"
CRT_LANG="${CRT_LANG:-ko}"
CRT_MODE="${CRT_MODE:-campaign}"
CRT_DATA_DIR="${CRT_DATA_DIR:-/opt/crt/data/json}"
CRT_MODS_DIR="${CRT_MODS_DIR:-}"
CRT_SAVE_FILE="${CRT_SAVE_FILE:-/var/lib/crt/campaign.json}"
CRT_AUTOSAVE_FILE="${CRT_AUTOSAVE_FILE:-/var/lib/crt/autosave.json}"

args=(
  --data-dir "${CRT_DATA_DIR}"
  --web "${CRT_BIND}:${CRT_PORT}"
  --lang "${CRT_LANG}"
  --save "${CRT_SAVE_FILE}"
  --autosave "${CRT_AUTOSAVE_FILE}"
)

if [[ -s "${CRT_SAVE_FILE}" ]]; then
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
    survival)
      args+=(--survival)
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
      printf 'unknown CRT_MODE=%s (expected campaign, survival, or tutorial)\n' "${CRT_MODE}" >&2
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
