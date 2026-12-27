"""Exercise the image's HTTP endpoints only inside a disposable, offline container."""

from email.parser import BytesHeaderParser
import json
import secrets
import subprocess
import sys


def check(container, mode):
    network = subprocess.check_output(
        ["docker", "inspect", "--format", "{{.HostConfig.NetworkMode}}", container], text=True)
    if network.strip() != "none" or mode not in ("guest", "lobby", "new"):
        raise SystemExit("Expected an isolated CRT test container")

    # Use only the image's existing Bash and cat, without a published port or
    # a mounted socket. Pass request bodies and disposable cookies over stdin.
    host = "guest.invalid" if mode == "guest" else "127.0.0.1"
    cookie = ""

    def request(path, data=None, expected=200):
        nonlocal cookie
        method = "GET" if data is None else "POST"
        body = b"" if data is None else json.dumps(data).encode()
        head = (f"{method} {path} HTTP/1.1\r\nHost: {host}\r\nOrigin: https://{host}\r\n"
                f"Content-Type: application/json\r\nContent-Length: {len(body)}\r\n"
                f"{cookie}Connection: close\r\n\r\n")
        raw = subprocess.check_output(
            ["docker", "exec", "-i", container, "bash", "-ec",
             'exec 3<>"/dev/tcp/127.0.0.1/$CRT_PORT"; cat >&3; cat <&3'],
            input=head.encode() + body, timeout=30)
        status, rest = raw.split(b"\r\n", 1)
        assert int(status.split()[1]) == expected, (path, status)
        headers, payload = rest.split(b"\r\n\r\n", 1)
        fields = BytesHeaderParser().parsebytes(headers)
        assert len(payload) == int(fields["Content-Length"])
        if "Set-Cookie" in fields:
            value, *flags = fields["Set-Cookie"].split("; ")
            assert {"HttpOnly", "SameSite=Strict", "Path=/"} <= set(flags)
            if mode == "guest":
                assert value.startswith("__Host-crt_guest=") and "Secure" in flags
            else:
                assert mode == "lobby" and value.startswith("crt_lobby=")
            if path == "/api/lobby/logout":
                assert "Max-Age=0" in flags
                # Keep sending the old cookie to verify server-side revocation.
            else:
                assert expected == 200 and not cookie
                assert path == ("/api/lobby/play" if mode == "guest" else "/api/lobby/register")
                cookie = f"Cookie: {value}\r\n"
        return json.loads(payload) if expected == 200 else None

    catalog = request("/api/creation?lang=ko")
    scene = next(s for s in catalog["scenarios"] if s["id"] == "infected")
    assert "sloc_school" in scene["locations"]
    character = {"name": "Robin", "scenario": scene["id"], "location": "sloc_school"}
    draft = {"seed": "42", "character": character}
    assert request("/api/creation/preview?lang=ko", draft)["valid"]
    if mode == "new":
        assert request("/api/status")["creating"]
        assert request("/api/creation/start", draft)["ok"]
        assert "creating" not in request("/api/status")
    else:
        status = request("/api/lobby/status")
        assert status["user"] is None and not status["saves"] and not status["active_rooms"]
        play = {"action": "new", "draft": draft, "expected_user": None}
        if mode == "lobby":
            request("/api/lobby/play", play, expected=401)
            account = request("/api/lobby/register",
                              {"username": "player", "password": secrets.token_hex(16)})
            play["expected_user"] = account["user"]["id"]
        else:
            assert status["guest_idle_seconds"] == 1800 and not cookie
            request("/api/lobby/register", {}, expected=404)
        launch = request("/api/lobby/play", play)
        assert cookie and launch["ok"] and not launch["resumed"]
        player = request("/api/lobby/status")
        saved, = player["saves"]
        assert saved["survivor"]["name"] == character["name"]
        assert saved["save_id"] == launch["save_id"] == player["active_room"]["save_id"]
        resume = {"action": "resume", "save_id": saved["save_id"],
                  "expected_user": player["user"]["id"]}
        resumed = request("/api/lobby/play", resume)
        assert resumed["resumed"] and resumed["play_url"] == launch["play_url"]
        assert request("/api/lobby/logout", {"expected_user": player["user"]["id"]})["ok"]
        revoked = request("/api/lobby/status")
        assert revoked["user"] is None and not revoked["saves"]
    print(f"Passed {mode} character creation checks on the isolated container loopback")


if __name__ == "__main__":
    check(*sys.argv[1:])
