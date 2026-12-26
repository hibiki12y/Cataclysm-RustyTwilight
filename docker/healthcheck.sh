#!/usr/bin/env bash
set -euo pipefail

port="${CRT_PORT:-8080}"
exec 3<>"/dev/tcp/127.0.0.1/${port}"
printf 'HEAD / HTTP/1.1\r\nHost: 127.0.0.1:%s\r\nConnection: close\r\n\r\n' "${port}" >&3
IFS= read -r status <&3
exec 3<&- 3>&-
[[ "${status}" == "HTTP/1.1 200 OK"* ]]
