#!/usr/bin/env python3
"""Check the guest page, read-only status and lobby WebSocket without creating a game."""

import argparse
import base64
import hashlib
import http.client
import json
import re
import secrets
import sys


DEFAULT_HOST = "crt.dream-journey.io"


def dns_name(value):
    name = value.lower()
    if (
        len(name) > 253
        or "." not in name
        or not name.rsplit(".", 1)[-1][:1].isalpha()
        or any(
            re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", part) is None
            for part in name.split(".")
        )
    ):
        raise argparse.ArgumentTypeError("Expected one DNS name without a port or path")
    return name


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_redirect(host):
    # Never send credentials over HTTP or follow a redirect to another host.
    conn = http.client.HTTPConnection(host, timeout=12)
    try:
        conn.request("GET", "/", headers={"Connection": "close"})
        response = conn.getresponse()
        require(response.status in (301, 302, 307, 308), "Missing HTTP to HTTPS redirect")
        require(response.getheader("Location") == f"https://{host}/", "Unexpected redirect target")
        print(f"PASS  HTTP {response.status} to https://{host}/")
    finally:
        conn.close()


def check(host, public):
    if public:
        check_redirect(host)
    for path in ("/", "/api/lobby/status", "/ws/lobby"):
        if public:
            conn = http.client.HTTPSConnection(host, timeout=12)
        else:
            conn = http.client.HTTPConnection("127.0.0.1", 8080, timeout=8)
        try:
            headers = {"Host": host, "Connection": "close"}
            if path == "/ws/lobby":
                key = base64.b64encode(secrets.token_bytes(16)).decode("ascii")
                headers.update({
                    "Origin": "https://" + host,
                    "Connection": "Upgrade",
                    "Upgrade": "websocket",
                    "Sec-WebSocket-Version": "13",
                    "Sec-WebSocket-Key": key,
                })
            conn.request("GET", path, headers=headers)
            response = conn.getresponse()
            expected = 101 if path == "/ws/lobby" else 200
            require(response.status == expected, f"{path} HTTP {response.status}, expected {expected}")
            cookies = response.headers.get_all("Set-Cookie", [])
            require(
                not any(c.startswith(("__Host-crt_guest=", "crt_guest=")) for c in cookies),
                "Read-only request created a guest cookie",
            )
            if path == "/":
                require(response.getheader("X-Frame-Options", "").upper() == "DENY", "Frame protection missing")
                require(response.getheader("X-Content-Type-Options", "").lower() == "nosniff", "Missing nosniff")
                require(response.getheader("Referrer-Policy", "").lower() == "no-referrer", "Missing no-referrer")
                csp = {item.strip() for item in response.getheader("Content-Security-Policy", "").split(";")}
                require({"connect-src 'self'", "frame-ancestors 'none'"} <= csp, "Unexpected content security policy")
                page = response.read(256 * 1024)
                require(b'lobby.js' in page and b'id="guest-notice"' in page, "Missing guest client")
            elif path == "/api/lobby/status":
                require("no-store" in response.getheader("Cache-Control", "").lower(), "Missing no-store")
                require(response.getheader("CF-Cache-Status", "").upper() != "HIT", "Cached lobby response")
                status = json.loads(response.read(1024 * 1024))
                require(isinstance(status, dict) and "user" in status, "Unexpected status response")
                require(status["user"] is None and status.get("saves") == [], "Unexpected session")
                require(status.get("guest_idle_seconds") == 1800, "Expected 30-minute guest saves")
                capacity = status.get("max_users")
                require(type(capacity) is int and 1 <= capacity <= 32, "Unexpected lobby capacity")
            else:
                require(response.getheader("Upgrade", "").lower() == "websocket", "Missing upgrade")
                # RFC 6455 handshake confirmation, independent of any player cookie.
                challenge = (key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode("ascii")
                accept = base64.b64encode(hashlib.sha1(challenge).digest()).decode("ascii")
                require(response.getheader("Sec-WebSocket-Accept") == accept, "Wrong WebSocket response")
            print(f"PASS  {path}  HTTP {response.status}")
        finally:
            conn.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--hostname", type=dns_name, default=DEFAULT_HOST)
    parser.add_argument("--public", action="store_true", help="Check the live HTTPS endpoint instead of loopback")
    args = parser.parse_args()
    try:
        print("Public HTTPS" if args.public else "Loopback only", args.hostname)
        check(args.hostname, args.public)
    except (OSError, http.client.HTTPException, ValueError) as error:
        print(f"FAIL  {error}", file=sys.stderr)
        sys.exit(1)
