#!/usr/bin/env python3
"""Unbounded continuous pioneer campaign loop for Cataclysm: Rusty Twilight.

Drives one persistent real `crt` campaign save epoch after epoch (NO day/year cap!),
never resetting to Day 1, actively expanding across three axes every epoch:
  A. Vehicle & fleet engineering (repair, install, extend, refuel, charge, cable, drive)
  B. Base & settlement expansion (construct, farm till/sow/harvest, power grid, zones, NPCs)
  C. Outward frontier exploration (cross road exits into generated frontier regions & beyond)

Uses a pure-stdlib RFC 6455 WebSocket client against `crt --web 127.0.0.1:0` so the world
stays loaded in memory with live `WireScene` decoding for BFS pathfinding, saves cleanly
to `campaign.json`, reloads in a fresh `crt` process to measure `reload_ms` and inspect full
checkpoint metrics, maintains rolling backups (last N only, disk-safe), appends telemetry to
`epochs.jsonl`, and captures full-window Korean UI screenshots via Playwright Chromium.
"""

from __future__ import annotations

import argparse
import base64
import collections
import hashlib
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any
from urllib.parse import urlparse

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_DATA_DIR = ROOT / "data" / "json"
DEFAULT_PLAYWRIGHT = os.environ.get("CRT_PLAYWRIGHT_DIR") or "playwright-core"
DEFAULT_MAX_BACKUPS = 3
DEFAULT_BACKUP_LIMIT_BYTES = 900 * 1024 * 1024  # stay safely under 1 GiB

IMPASSABLE_SUBSTRINGS = (
    "wall",
    "window",
    "fence",
    "hedge",
    "tree",
    "trunk",
    "pit_spiked",
    "lava",
    "chasm",
    "deep",
    "water_dp",
    "water_moving_dp",
    "open_air",
    "empty",
    "rack",
    "counter",
    "bench",
    "table",
    "bed",
    "fridge",
    "oven",
    "stove",
    "bookcase",
    "locker",
    "crate",
    "sofa",
    "chair",
    "dresser",
    "console",
    "machinery",
    "pump",
    "tank",
    "boiler",
    "kiln",
    "forge",
    "altar",
    "statue",
    "boulder",
    "rock",
    "column",
    "pillar",
    "bars",
    "door_locked",
    "door_metal_locked",
    "door_boarded",
    "door_c",
    "curtain",
    "palisade",
    "shrub",
    "bush",
    "solar_unit",
    "solar_panel",
    "battery_storage",
    "barricade",
)

DOOR_CLOSED_SUBSTRINGS = ("door_c", "door_metal_c", "door_glass_c", "gate_c", "window_closed")
PASSABLE_OVERRIDES = (
    "floor",
    "dirt",
    "grass",
    "pavement",
    "sidewalk",
    "linoleum",
    "carpet",
    "gravel",
    "sand",
    "mud",
    "bridge",
    "road",
    "rail",
    "stairs",
    "ramp",
    "manhole",
    "grate",
    "door_o",
    "door_metal_o",
    "door_glass_o",
    "gate_o",
    "shallow",
    "water_sh",
)


def run_cmd(cmd: list[str], cwd: Path, timeout: int = 240) -> tuple[subprocess.CompletedProcess[str], float]:
    t0 = time.perf_counter()
    proc = subprocess.run(
        cmd,
        cwd=cwd,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    if proc.returncode != 0:
        raise RuntimeError(
            f"command failed ({proc.returncode}): {' '.join(cmd)}\n"
            f"stdout:\n{proc.stdout[-1500:]}\nstderr:\n{proc.stderr[-1500:]}"
        )
    return proc, elapsed_ms


def crt_version(crt: Path) -> str:
    proc = subprocess.run([str(crt), "--version"], capture_output=True, text=True, timeout=15)
    text = (proc.stdout or proc.stderr).strip()
    m = re.search(r"(\d+\.\d+\.\d+)", text)
    return m.group(1) if m else text[:32]


def enforce_rolling_backups(backup_dir: Path, keep: int, limit_bytes: int) -> None:
    if not backup_dir.exists():
        return
    files = sorted(backup_dir.glob("epoch-*.json"), key=lambda p: p.name)
    while len(files) > keep:
        files.pop(0).unlink(missing_ok=True)
    while files and sum(p.stat().st_size for p in files) > limit_bytes:
        files.pop(0).unlink(missing_ok=True)


def save_rolling_backup(save_path: Path, backup_dir: Path, epoch: int, keep: int) -> Path:
    backup_dir.mkdir(parents=True, exist_ok=True)
    dst = backup_dir / f"epoch-{epoch:04d}.json"
    shutil.copy2(save_path, dst)
    enforce_rolling_backups(backup_dir, keep=keep, limit_bytes=DEFAULT_BACKUP_LIMIT_BYTES)
    return dst


def _is_door_change(change: dict[str, Any]) -> bool:
    ter = str(change.get("terrain") or "")
    return ter in (
        "t_door_o",
        "t_door_c",
        "t_door_metal_o",
        "t_door_metal_c",
        "t_door_glass_o",
        "t_door_glass_c",
        "t_chaingate_o",
        "t_chaingate_c",
    )


SEASON_ORDER = {"spring": 0, "summer": 1, "autumn": 2, "winter": 3}


def _extract_clock_days(snap: dict[str, Any], season_days: int = 91) -> int | None:
    hud = snap.get("hud") or {}
    clk = hud.get("clock") or {}
    if not isinstance(clk, dict):
        return None
    if isinstance(clk.get("days"), (int, float)):
        return int(clk["days"])
    year = clk.get("year")
    season = str(clk.get("season", "")).lower()
    day = clk.get("day")
    if isinstance(year, (int, float)) and season in SEASON_ORDER and isinstance(day, (int, float)):
        return (int(year) - 1) * 4 * season_days + SEASON_ORDER[season] * season_days + (int(day) - 1)
    return None


def _extract_hp(snap: dict[str, Any]) -> int:
    hud = snap.get("hud") or {}
    health = hud.get("health")
    if isinstance(health, dict) and isinstance(health.get("value"), (int, float)):
        return int(health["value"])
    if isinstance(hud.get("hp"), (int, float)):
        return int(hud["hp"])
    st = snap.get("status") or {}
    if isinstance(st.get("hp"), (int, float)):
        return int(st["hp"])
    return 100


def _pick_row_shortcut(rows: list[Any], prefer: tuple[str, ...] = ()) -> str | None:
    enabled = [r for r in rows if isinstance(r, dict) and r.get("enabled", True)]
    if prefer:
        for kw in prefer:
            for r in enabled:
                text = " ".join(str(c) for c in (r.get("cells") or [])).lower()
                if kw in text and r.get("shortcut"):
                    return str(r["shortcut"])[0]
    for r in enabled:
        if r.get("shortcut"):
            return str(r["shortcut"])[0]
    return None


def next_epoch_number(epochs_jsonl: Path) -> int:
    if not epochs_jsonl.exists():
        return 1
    last = 0
    for line in epochs_jsonl.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            row = json.loads(line)
            last = max(last, int(row.get("epoch", 0)))
        except (ValueError, TypeError):
            continue
    return last + 1


def _is_walkable_tile(ter_id: str, furn_id: str | None, has_vehicle: bool) -> bool:
    if has_vehicle:
        return True  # boarding/crossing vehicle deck is allowed; collision handled gracefully
    for check in (furn_id, ter_id):
        if not check:
            continue
        low = check.lower()
        if any(tok in low for tok in DOOR_CLOSED_SUBSTRINGS):
            return True
        if any(tok in low for tok in IMPASSABLE_SUBSTRINGS):
            if not any(ok in low for ok in PASSABLE_OVERRIDES):
                return False
            # Override only if it's genuinely an open floor/door/stair rather than e.g. wall_floor
            if any(bad in low for bad in ("wall", "window_frame", "locked", "fence", "palisade", "rock", "bars")):
                return False
            if any(bad in low for bad in ("rack", "counter", "bench", "table", "bed", "fridge", "oven", "stove", "bookcase", "locker", "crate", "sofa", "chair", "dresser", "console", "boiler", "kiln", "forge")):
                return False
    return True


def _decode_squares(encoded: list[int], width: int) -> list[tuple[int, int]]:
    out: list[tuple[int, int]] = []
    last = 0
    for val in encoded:
        if val >= 0:
            idx = last + val
            out.append((idx % width, idx // width))
            last = idx
        else:
            for _ in range(-val):
                last += 1
                out.append((last % width, last // width))
    return out


class StdlibWebSocket:
    """Minimal RFC 6455 text WebSocket client over Python stdlib socket."""

    def __init__(self, origin_url: str, timeout: float = 30.0) -> None:
        parsed = urlparse(origin_url)
        self.host = parsed.hostname or "127.0.0.1"
        self.port = parsed.port or 80
        self.sock = socket.create_connection((self.host, self.port), timeout=timeout)
        self.sock.settimeout(timeout)
        self.buf = bytearray()
        key = base64.b64encode(os.urandom(16)).decode("ascii")
        req = (
            f"GET /ws HTTP/1.1\r\n"
            f"Host: {self.host}:{self.port}\r\n"
            f"Origin: http://{self.host}:{self.port}\r\n"
            f"Upgrade: websocket\r\n"
            f"Connection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\n"
            f"Sec-WebSocket-Version: 13\r\n\r\n"
        )
        self.sock.sendall(req.encode("ascii"))
        header_end = b"\r\n\r\n"
        while header_end not in self.buf:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise ConnectionError("WebSocket handshake closed unexpectedly")
            self.buf.extend(chunk)
        split = self.buf.index(header_end) + 4
        head = bytes(self.buf[:split]).decode("latin-1")
        del self.buf[:split]
        if "101" not in head.splitlines()[0]:
            raise ConnectionError(f"WebSocket handshake failed: {head.splitlines()[0]}")
        expected = base64.b64encode(
            hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode("ascii")).digest()
        ).decode("ascii")
        if expected not in head:
            raise ConnectionError("WebSocket Sec-WebSocket-Accept mismatch")

    def _read_exact(self, n: int) -> bytes:
        while len(self.buf) < n:
            chunk = self.sock.recv(max(4096, n - len(self.buf)))
            if not chunk:
                raise ConnectionError("WebSocket EOF")
            self.buf.extend(chunk)
        out = bytes(self.buf[:n])
        del self.buf[:n]
        return out

    def _send_frame(self, opcode: int, payload: bytes) -> None:
        mask = os.urandom(4)
        length = len(payload)
        head = bytearray([0x80 | opcode])
        if length < 126:
            head.append(0x80 | length)
        elif length < 65536:
            head.append(0x80 | 126)
            head.extend(struct.pack("!H", length))
        else:
            head.append(0x80 | 127)
            head.extend(struct.pack("!Q", length))
        head.extend(mask)
        masked = bytes(b ^ mask[i & 3] for i, b in enumerate(payload))
        self.sock.sendall(bytes(head) + masked)

    def send_json(self, obj: dict[str, Any]) -> None:
        self._send_frame(0x1, json.dumps(obj, separators=(",", ":")).encode("utf-8"))

    def recv_json(self) -> dict[str, Any]:
        fragments: list[bytes] = []
        while True:
            b0, b1 = self._read_exact(2)
            fin = (b0 & 0x80) != 0
            opcode = b0 & 0x0F
            masked = (b1 & 0x80) != 0
            length = b1 & 0x7F
            if length == 126:
                (length,) = struct.unpack("!H", self._read_exact(2))
            elif length == 127:
                (length,) = struct.unpack("!Q", self._read_exact(8))
            mask = self._read_exact(4) if masked else b""
            data = self._read_exact(length)
            if masked:
                data = bytes(b ^ mask[i & 3] for i, b in enumerate(data))
            if opcode == 0x9:  # ping
                self._send_frame(0xA, data)
                continue
            if opcode == 0xA:  # pong
                continue
            if opcode == 0x8:  # close
                raise ConnectionError("WebSocket closed by server")
            if opcode in (0x1, 0x0):
                fragments.append(data)
                if fin:
                    return json.loads(b"".join(fragments).decode("utf-8"))
            else:
                raise ConnectionError(f"Unsupported WebSocket opcode: {opcode}")

    def close(self) -> None:
        try:
            self._send_frame(0x8, b"")
        except OSError:
            pass
        try:
            self.sock.close()
        except OSError:
            pass


class LiveScene:
    """Tracks decoded terrain, furniture, vehicles, monsters, and NPCs from `WireScene`."""

    def __init__(self) -> None:
        self.zone = ""
        self.floor = 0
        self.width = 120
        self.height = 120
        self.ids: list[str] = []
        self.tiles: dict[tuple[int, int], tuple[str, str | None, bool, bool]] = {}
        self.player: tuple[int, int] = (0, 0)
        self.monsters: list[tuple[int, int]] = []
        self.npcs: list[tuple[int, int]] = []

    def _id(self, idx: int | None) -> str:
        if idx is None or idx < 0 or idx >= len(self.ids):
            return ""
        return self.ids[idx]

    def apply(self, scene: dict[str, Any]) -> None:
        is_delta = bool(scene.get("delta", False))
        zone = str(scene.get("zone", self.zone))
        floor = int(scene.get("floor", self.floor))
        if not is_delta or zone != self.zone or floor != self.floor:
            self.tiles.clear()
            self.ids = list(scene.get("ids") or [])
        else:
            if "ids" in scene and scene["ids"] is not None:
                self.ids = list(scene["ids"])
            self.ids.extend(scene.get("ids_append") or [])
        self.zone = zone
        self.floor = floor
        self.width = int(scene.get("width", self.width))
        self.height = int(scene.get("height", self.height))

        for pt in scene.get("removed") or []:
            self.tiles.pop((int(pt[0]), int(pt[1])), None)

        for entry in scene.get("cells") or []:
            if "squares" in entry:
                ter = self._id((entry.get("terrain") or {}).get("id"))
                furn = self._id((entry.get("furniture") or {}).get("id")) or None
                walkable = _is_walkable_tile(ter, furn, False)
                for xy in _decode_squares(entry["squares"], self.width):
                    self.tiles[xy] = (ter, furn, False, walkable)
            elif entry.get("seen") == "shown":
                at = entry["at"]
                xy = (int(at["x"]), int(at["y"]))
                ter = self._id((entry.get("terrain") or {}).get("id"))
                furn = self._id((entry.get("furniture") or {}).get("id")) or None
                has_veh = bool((entry.get("contents") or {}).get("vehicle"))
                self.tiles[xy] = (ter, furn, has_veh, _is_walkable_tile(ter, furn, has_veh))
            elif entry.get("seen") == "memory":
                at = entry["at"]
                xy = (int(at["x"]), int(at["y"]))
                ter = self._id((entry.get("terrain") or {}).get("id"))
                furn = self._id((entry.get("furniture") or {}).get("id")) or None
                has_veh = bool(entry.get("vehicle"))
                self.tiles[xy] = (ter, furn, has_veh, _is_walkable_tile(ter, furn, has_veh))

        for entry in scene.get("mem") or []:
            if isinstance(entry, list) and len(entry) >= 3:
                if isinstance(entry[0], str) and isinstance(entry[1], list):
                    # Alike memory entries keep prior terrain if length == 3 with 0.
                    if len(entry) >= 5 and isinstance(entry[3], dict):
                        ter = self._id(entry[3].get("id"))
                        furn = self._id(entry[4].get("id")) if isinstance(entry[4], dict) else None
                        w = _is_walkable_tile(ter, furn, False)
                        for xy in _decode_squares(entry[1], self.width):
                            self.tiles[xy] = (ter, furn, False, w)
                elif isinstance(entry[0], int) and isinstance(entry[1], int):
                    xy = (entry[0], entry[1])
                    if len(entry) >= 5 and isinstance(entry[3], dict):
                        ter = self._id(entry[3].get("id"))
                        furn = self._id(entry[4].get("id")) if isinstance(entry[4], dict) else None
                        has_veh = len(entry) >= 6 and isinstance(entry[5], dict)
                        self.tiles[xy] = (ter, furn, has_veh, _is_walkable_tile(ter, furn, has_veh))

        p = scene.get("player") or {}
        if "at" in p:
            self.player = (int(p["at"]["x"]), int(p["at"]["y"]))
        self.monsters = [(int(m["at"]["x"]), int(m["at"]["y"])) for m in (scene.get("monsters") or []) if "at" in m]
        self.npcs = [(int(n["at"]["x"]), int(n["at"]["y"])) for n in (scene.get("npcs") or []) if "at" in n]

    def bfs_path(
        self,
        goal_xy: tuple[int, int],
        max_steps: int = 240,
        allow_adjacent: bool = True,
        extra_blocked: set[tuple[int, int]] | None = None,
    ) -> list[tuple[int, int]]:
        start = self.player
        if start == goal_xy:
            return []
        if allow_adjacent and abs(start[0] - goal_xy[0]) + abs(start[1] - goal_xy[1]) <= 1:
            return []
        blocked_mon = set(self.monsters)
        blocked_npc = set(self.npcs)
        blocked_extra = extra_blocked or set()
        q: collections.deque[tuple[int, int]] = collections.deque([start])
        prev: dict[tuple[int, int], tuple[int, int] | None] = {start: None}
        best = start
        best_dist = abs(start[0] - goal_xy[0]) + abs(start[1] - goal_xy[1])
        visited = 0
        while q and visited < 20000:
            cur = q.popleft()
            visited += 1
            d = abs(cur[0] - goal_xy[0]) + abs(cur[1] - goal_xy[1])
            if d < best_dist:
                best_dist = d
                best = cur
            if cur == goal_xy or (allow_adjacent and d <= 1):
                best = cur
                break
            cx, cy = cur
            for dx, dy in ((0, -1), (1, 0), (0, 1), (-1, 0)):
                nx, ny = cx + dx, cy + dy
                if not (0 <= nx < self.width and 0 <= ny < self.height):
                    continue
                if (nx, ny) in prev:
                    continue
                tile = self.tiles.get((nx, ny))
                # Unknown fog-of-war tiles are explored optimistically toward the goal.
                walkable = True if tile is None else tile[3]
                if (nx, ny) != goal_xy:
                    if (
                        not walkable
                        or (nx, ny) in blocked_mon
                        or (nx, ny) in blocked_npc
                        or (nx, ny) in blocked_extra
                    ):
                        continue
                prev[(nx, ny)] = cur
                q.append((nx, ny))
        path: list[tuple[int, int]] = []
        node: tuple[int, int] | None = best
        while node is not None and node != start:
            path.append(node)
            node = prev.get(node)
        path.reverse()
        return path[:max_steps]


class CrtWebSession:
    """One running `crt --web` server driven by `StdlibWebSocket`."""

    def __init__(self, crt: Path, data_dir: Path, work_dir: Path, save_path: Path, lang: str) -> None:
        self.crt = crt
        self.data_dir = data_dir
        self.work_dir = work_dir
        self.save_path = save_path
        self.lang = lang
        self.proc: subprocess.Popen[str] | None = None
        self.ws: StdlibWebSocket | None = None
        self.scene = LiveScene()
        self.snap: dict[str, Any] = {}
        self.turn_samples_ms: list[float] = []
        self.anomalies: list[str] = []
        self.refusals: list[str] = []

    def __enter__(self) -> CrtWebSession:
        cmd = [
            str(self.crt),
            "--web",
            "127.0.0.1:0",
            "--data-dir",
            str(self.data_dir),
            "--lang",
            self.lang,
            "--load",
            str(self.save_path),
            "--save",
            str(self.save_path),
        ]
        self.proc = subprocess.Popen(
            cmd,
            cwd=self.work_dir,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
        )
        assert self.proc.stderr is not None
        deadline = time.monotonic() + 30.0
        origin = None
        log_buf = ""
        while time.monotonic() < deadline:
            line = self.proc.stderr.readline()
            if not line:
                if self.proc.poll() is not None:
                    raise RuntimeError(f"crt --web exited early ({self.proc.returncode}): {log_buf}")
                time.sleep(0.05)
                continue
            log_buf += line
            m = re.search(r"listening on (http://127\.0\.0\.1:\d+)", log_buf)
            if m:
                origin = m.group(1)
                break
        if not origin:
            self.close()
            raise RuntimeError(f"crt --web timed out waiting for listener: {log_buf}")
        self.ws = StdlibWebSocket(origin, timeout=45.0)
        welcome = self.ws.recv_json()
        self._ingest(welcome)
        return self

    def __exit__(self, *_: object) -> None:
        self.close()

    def close(self) -> None:
        if self.ws is not None:
            self.ws.close()
            self.ws = None
        if self.proc is not None:
            if self.proc.poll() is None:
                self.proc.terminate()
                try:
                    self.proc.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    self.proc.kill()
                    self.proc.wait(timeout=5)
            self.proc = None

    def _ingest(self, msg: dict[str, Any]) -> None:
        snap = msg.get("snapshot")
        if isinstance(snap, dict):
            self.snap = snap
            sc = snap.get("scene")
            if isinstance(sc, dict):
                self.scene.apply(sc)
        if msg.get("type") == "refused":
            code = msg.get("code")
            if code:
                self.refusals.append(str(code))

    def cmd(self, command: dict[str, Any]) -> dict[str, Any]:
        assert self.ws is not None
        t0 = time.perf_counter()
        self.ws.send_json({"type": "command", "command": command})
        msg = self.ws.recv_json()
        dt = (time.perf_counter() - t0) * 1000.0
        self.turn_samples_ms.append(dt)
        self._ingest(msg)
        return msg

    def key(self, ch: str) -> dict[str, Any]:
        return self.cmd({"cmd": "key", "key": ch})

    def press_char(self, ch: str) -> dict[str, Any]:
        return self.cmd({"cmd": "press", "key": {"char": ch}})

    def back(self) -> None:
        for _ in range(8):
            mode = self.snap.get("mode")
            if mode == "move" and not self.snap.get("question") and not self.snap.get("list"):
                break
            if mode == "nearby":
                self.key(",")
                continue
            r = self.cmd({"cmd": "back"})
            if r.get("type") == "refused":
                self.cmd({"cmd": "press", "key": "esc"})
        if self.snap.get("mode") != "move":
            self.anomalies.append(f"stuck_in_mode:{self.snap.get('mode')}")

    def save(self) -> float:
        self.back()
        t0 = time.perf_counter()
        self.press_char("p")
        return (time.perf_counter() - t0) * 1000.0

    def _adjacent_monsters(self) -> list[tuple[int, int]]:
        px, py = self.scene.player
        return [
            (mx, my)
            for (mx, my) in self.scene.monsters
            if abs(mx - px) + abs(my - py) == 1
        ]

    def break_grab_if_held(self) -> bool:
        if not self.snap.get("grabbed"):
            return False
        self.back()
        self.key("@")
        self.key("G")
        self.back()
        return True

    def fight_adjacent(self, max_swings: int = 12) -> int:
        swings = 0
        for _ in range(max_swings):
            if self.snap.get("mode") in ("dead", "ended"):
                break
            self.break_grab_if_held()
            adj = self._adjacent_monsters()
            if not adj:
                break
            mx, my = adj[0]
            px, py = self.scene.player
            k = {(0, -1): "w", (1, 0): "d", (0, 1): "s", (-1, 0): "a"}.get((mx - px, my - py))
            if not k:
                break
            self.key(k)
            swings += 1
            if self.snap.get("question"):
                self.cmd({"cmd": "back"})
        return swings

    def equip_starting_weapon(self, items: list[dict[str, Any]]) -> bool:
        for item in items:
            if item.get("id") in ("bat", "cudgel", "2h_flail_wood", "pipe", "crowbar") and item.get("position"):
                pos = item["position"]
                if len(pos) == 2 and self.walk_toward((int(pos[0]), int(pos[1])), max_steps=20, allow_adjacent=False):
                    # Pickup the bat directly via nearby list (Enter picks up item on tile).
                    self.key(",")
                    if self.snap.get("mode") == "nearby":
                        self.cmd({"cmd": "press", "key": "enter"})
                        self.back()
                    # Try wielding it if carried (`;` -> pick or `=` menu).
                    self.key(";")
                    if self.snap.get("mode") in ("carried", "inventory"):
                        self.key("e")
                        self.back()
                    self.back()
                    return True
        return False

    def _is_dangerous_tile(self, xy: tuple[int, int]) -> bool:
        tile = self.scene.tiles.get(xy)
        if tile is None:
            return False
        ter = (tile[0] or "").lower()
        return any(tok in ter for tok in ("water_dp", "water_moving_dp", "lava", "chasm", "open_air", "pit_spiked"))

    def step_dir(self, dx: int, dy: int, allow_danger: bool = False) -> bool:
        key = {(0, -1): "w", (1, 0): "d", (0, 1): "s", (-1, 0): "a"}.get((dx, dy))
        if not key:
            return False
        self.break_grab_if_held()
        before = self.scene.player
        before_zone = self.scene.zone
        if not allow_danger and self._is_dangerous_tile((before[0] + dx, before[1] + dy)):
            return False
        msg = self.key(key)
        # Auto-decline modal prompts that are not zone exits.
        if self.snap.get("question"):
            self.cmd({"cmd": "back"})
        if self.scene.zone != before_zone or self.scene.player != before:
            return True
        # An enemy might stand on the target tile; fight if adjacent.
        if (before[0] + dx, before[1] + dy) in set(self.scene.monsters):
            self.fight_adjacent(max_swings=6)
            return self.scene.player != before or self.scene.zone != before_zone
        # Door might have opened in place; retry once.
        if msg.get("type") != "refused":
            msg2 = self.key(key)
            if self.scene.zone != before_zone or self.scene.player != before:
                return True
            if msg2.get("type") == "refused":
                return False
        return False

    def walk_toward(self, target: tuple[int, int], max_steps: int = 80, allow_adjacent: bool = True) -> bool:
        self.back()
        start_zone = self.scene.zone
        runtime_blocked: set[tuple[int, int]] = set()
        steps_used = 0
        stalls = 0
        while steps_used < max_steps:
            if self.scene.zone != start_zone:
                return True
            cur = self.scene.player
            if cur == target or (allow_adjacent and abs(cur[0] - target[0]) + abs(cur[1] - target[1]) <= 1):
                return True
            path = self.scene.bfs_path(
                target,
                max_steps=min(20, max_steps - steps_used),
                allow_adjacent=allow_adjacent,
                extra_blocked=runtime_blocked,
            )
            if not path:
                # Greedy sidestep fallback around unknown/edge obstacle.
                dx = 0 if target[0] == cur[0] else (1 if target[0] > cur[0] else -1)
                dy = 0 if target[1] == cur[1] else (1 if target[1] > cur[1] else -1)
                candidates = [(dx, 0), (0, dy), (0, -1), (1, 0), (0, 1), (-1, 0)]
                moved = False
                for sdx, sdy in candidates:
                    if (sdx, sdy) == (0, 0):
                        continue
                    nxt = (cur[0] + sdx, cur[1] + sdy)
                    if nxt in runtime_blocked:
                        continue
                    if not (0 <= nxt[0] < self.scene.width and 0 <= nxt[1] < self.scene.height):
                        continue
                    tile = self.scene.tiles.get(nxt)
                    if tile is not None and not tile[3]:
                        runtime_blocked.add(nxt)
                        continue
                    if self._is_dangerous_tile(nxt):
                        runtime_blocked.add(nxt)
                        continue
                    steps_used += 1
                    if self.step_dir(sdx, sdy):
                        moved = True
                        break
                    runtime_blocked.add(nxt)
                if not moved:
                    return False
                stalls = 0
                continue
            moved_any = False
            for nxt in path:
                if self.scene.zone != start_zone or steps_used >= max_steps:
                    break
                cur = self.scene.player
                dx = nxt[0] - cur[0]
                dy = nxt[1] - cur[1]
                steps_used += 1
                if self.step_dir(dx, dy):
                    moved_any = True
                else:
                    runtime_blocked.add(nxt)
                    break
            if not moved_any:
                stalls += 1
                if stalls >= 6:
                    return False
            else:
                stalls = 0
        cur = self.scene.player
        return self.scene.zone != start_zone or cur == target or (
            allow_adjacent and abs(cur[0] - target[0]) + abs(cur[1] - target[1]) <= 1
        )

    def probe_vehicle_ops(self) -> dict[str, int]:
        """Open vehicle menu (`$`) and exercise repair/install/extend/charge/cable/refuel options."""
        ops = {"opened": 0, "repair_tries": 0, "install_tries": 0, "charge_tries": 0, "cable_tries": 0, "drive_tries": 0}
        self.fight_adjacent(max_swings=6)
        self.back()
        msg = self.key("$")
        if msg.get("type") == "refused" or self.snap.get("mode") != "vehicle":
            return ops
        ops["opened"] = 1
        for label, k in (
            ("repair_tries", "m"),
            ("charge_tries", "c"),
            ("cable_tries", "="),
            ("install_tries", "i"),
            ("drive_tries", "g"),
        ):
            r = self.key(k)
            ops[label] += 1
            lst = self.snap.get("list") or {}
            rows = lst.get("rows") or []
            if rows:
                sc = _pick_row_shortcut(rows, ("frame", "battery", "solar", "wheel", "seat", "trunk", "panel"))
                if sc:
                    self.key(sc)
            if k == "g" and self.snap.get("mode") == "vehicle":
                # Gentle 1-tile throttle probe if controls work; brake cleanly before closing.
                self.key("w")
                self.key("s")
            if self.snap.get("question"):
                self.cmd({"cmd": "back"})
            if r.get("type") == "refused" and self.snap.get("mode") != "vehicle":
                break
            for _ in range(2):
                if self.snap.get("mode") == "vehicle" and not self.snap.get("list"):
                    break
                self.cmd({"cmd": "back"})
            if self.snap.get("mode") != "vehicle":
                self.key("$")
                if self.snap.get("mode") != "vehicle":
                    break
        self.back()
        return ops

    def probe_homestead_ops(self) -> dict[str, int]:
        """Open homestead menu (`|`) and attempt tilling, building, inspecting, and grid work."""
        ops = {"opened": 0, "till_tries": 0, "build_tries": 0, "inspect_tries": 0, "wire_tries": 0}
        self.fight_adjacent(max_swings=4)
        self.back()
        msg = self.key("|")
        if msg.get("type") == "refused" or self.snap.get("mode") != "homestead":
            return ops
        ops["opened"] = 1
        for label, k in (("inspect_tries", "i"), ("till_tries", "t"), ("wire_tries", "w"), ("build_tries", "b")):
            self.key(k)
            ops[label] += 1
            if self.snap.get("mode") == "homestead":
                if k in ("i", "t", "w"):
                    self.key("d")
                elif k == "b" and self.snap.get("list"):
                    rows = self.snap["list"].get("rows") or []
                    sc = _pick_row_shortcut(rows, ("wall", "door", "window", "floor", "roof", "pit", "벽", "문", "바닥"))
                    if sc:
                        self.key(sc)
                        self.key("d")
            self.back()
            if self.snap.get("mode") != "homestead":
                self.key("|")
                if self.snap.get("mode") != "homestead":
                    break
        self.back()
        return ops

    def probe_community_npc(self) -> dict[str, int]:
        """Open community menu (`\"`) next to an NPC to talk, accept mission, recruit, and assign work."""
        ops = {"opened": 0, "talk_tries": 0, "accept_tries": 0, "persuade_tries": 0, "follow_tries": 0, "work_tries": 0}
        self.fight_adjacent(max_swings=4)
        self.back()
        msg = self.key('"')
        if msg.get("type") == "refused" or self.snap.get("mode") != "community":
            return ops
        ops["opened"] = 1
        for label, k in (
            ("talk_tries", "i"),
            ("accept_tries", "a"),
            ("persuade_tries", "p"),
            ("follow_tries", "f"),
            ("work_tries", "5"),
        ):
            self.key(k)
            ops[label] += 1
            if self.snap.get("question"):
                self.cmd({"cmd": "back"})
            self.back()
            if self.snap.get("mode") != "community":
                self.key('"')
                if self.snap.get("mode") != "community":
                    break
        self.back()
        return ops

    def walk_to_exit_via_overmap(self, direction: str) -> bool:
        """Use the real campaign overmap auto-walk (`m` -> `G` -> `>`) to follow roads to an exit."""
        self.back()
        start_zone = self.scene.zone
        self.key("m")
        if self.snap.get("mode") != "overmap":
            return False
        target_idx = {"north": 0, "east": 1, "south": 2, "west": 3}.get(direction, 0)
        for _ in range(target_idx):
            self.key("g")
        self.key(">")
        self.back()
        dir_step = {"north": (0, -1), "south": (0, 1), "east": (1, 0), "west": (-1, 0)}.get(direction)
        if dir_step and self.scene.zone == start_zone:
            self.step_dir(*dir_step)
        return self.scene.zone != start_zone

    def is_alive(self) -> bool:
        hud = self.snap.get("hud") or {}
        if hud.get("finished"):
            return False
        return _extract_hp(self.snap) > 0
    def hunt_nearby_monsters(self, max_dist: int = 8, max_steps: int = 35) -> int:
        fights = 0
        for _ in range(4):
            if self.snap.get("mode") in ("dead", "ended") or _extract_hp(self.snap) < 40:
                break
            px, py = self.scene.player
            near = sorted(
                [(abs(mx - px) + abs(my - py), (mx, my)) for (mx, my) in self.scene.monsters],
                key=lambda item: item[0],
            )
            if not near or near[0][0] > max_dist:
                break
            self.walk_toward(near[0][1], max_steps=max_steps, allow_adjacent=True)
            fights += self.fight_adjacent(max_swings=12)
        return fights

    def rest_days(self, target_days: int, season_days: int = 91, max_chunks: int = 240) -> int:
        """Advance time via the real `~` rest menu (`7` = 24h), verifying `hud.clock` actually advances."""
        start_days = _extract_clock_days(self.snap, season_days)
        last_days = start_days
        interrupted = 0
        for _ in range(min(max(target_days * 3, 1), max_chunks)):
            if start_days is not None and last_days is not None and (last_days - start_days) >= target_days:
                break
            if self.snap.get("mode") in ("dead", "ended"):
                self.anomalies.append("pioneer_died_or_ended")
                break
            self.break_grab_if_held()
            if self._adjacent_monsters():
                self.fight_adjacent(max_swings=12)
            hp = _extract_hp(self.snap)
            if hp < 45:
                self.anomalies.append(f"low_hp_during_rest:{hp}")
                break
            self.back()
            msg = self.key("~")
            if msg.get("type") == "refused" or self.snap.get("mode") != "rest":
                self.key(".")
                break
            r = self.key("7")  # 24h wait option in rest menu
            if r.get("type") == "refused":
                self.back()
                break
            self.back()
            cur_days = _extract_clock_days(self.snap, season_days)
            hud_msg = str((self.snap.get("hud") or {}).get("message") or "")
            if cur_days is not None and last_days is not None and cur_days == last_days:
                interrupted += 1
                if "적" in hud_msg or "enemy" in hud_msg.lower() or self._adjacent_monsters():
                    self.hunt_nearby_monsters(max_dist=10, max_steps=30)
                if interrupted >= 4:
                    self.anomalies.append(f"rest_interrupted_{interrupted}x_at_day_{cur_days}:{hud_msg[:60]}")
                    break
            else:
                interrupted = 0
            if cur_days is not None:
                last_days = cur_days
        if start_days is not None and last_days is not None:
            return max(0, last_days - start_days)
        return 0


def inspect_world_checkpoint(save_path: Path, report: dict[str, Any]) -> dict[str, Any]:
    raw = save_path.read_bytes()
    data = json.loads(raw)
    world = data.get("game", {}).get("state", {}).get("world", {})
    zones = world.get("zones", [])
    visited_ids = report.get("visited_zones") or [z.get("id", "") for z in zones]
    overmaps: set[tuple[int, int]] = set()
    for zid in visited_ids:
        if isinstance(zid, str) and zid.startswith("frontier/"):
            parts = zid.split("/")
            if len(parts) >= 3:
                try:
                    rx, ry = int(parts[1]), int(parts[2])
                    overmaps.add((rx // 36, ry // 36))
                except ValueError:
                    pass
    if not overmaps:
        overmaps.add((0, 0))

    base_constructed_tiles = 0
    doors_toggled = 0
    for z in zones:
        m = z.get("map")
        if not isinstance(m, dict):
            continue
        for ch in m.get("changes") or []:
            if isinstance(ch, dict) and _is_door_change(ch):
                doors_toggled += 1
            else:
                base_constructed_tiles += 1
    settlement_zones = (world.get("settlement") or {}).get("zones") or {}
    loot_zones = (world.get("loot_zones") or {}).get("zones") or []
    farm_plots = sum(
        1
        for lz in loot_zones
        if isinstance(lz, dict) and str(lz.get("type", "")).upper() == "FARM_PLOT"
    )
    if farm_plots == 0 and isinstance(settlement_zones, dict):
        for sz in settlement_zones.values():
            if isinstance(sz, dict):
                farm_plots += len(sz.get("crops") or sz.get("plots") or [])

    npcs = report.get("npcs") or []
    companions = sum(
        1
        for n in npcs
        if isinstance(n, dict) and n.get("duty") in ("follow", "guard_ally", "camp", "settle") and n.get("faction") == "your_followers"
    )
    if companions == 0:
        for n in ((world.get("community") or {}).get("npcs") or []):
            if isinstance(n, dict) and n.get("faction") == "your_followers":
                companions += 1

    vehicles = report.get("vehicles") or []
    veh_frames = 0
    veh_parts = 0
    veh_decks = 0
    for v in vehicles:
        if not isinstance(v, dict):
            continue
        parts = v.get("parts") or []
        veh_parts += len(parts)
        for p in parts:
            pname = str(p.get("part", ""))
            if pname.startswith("frame"):
                veh_frames += 1
            if "deck" in pname or int((p.get("offset") or [0, 0])[0]) > 10:
                veh_decks += 1
    saved_vehs = ((world.get("vehicles") or {}).get("vehicles") or [])
    cargo_items = 0
    for sv in saved_vehs:
        if isinstance(sv, dict):
            cargo_items += len(sv.get("cargo") or [])
            for p in sv.get("parts") or []:
                if isinstance(p, dict):
                    cargo_items += len(p.get("items") or p.get("cargo") or [])

    grid = report.get("grid") or {}
    total_stored_kj = grid.get("stored_kj", 0)
    if isinstance(settlement_zones, dict):
        saved_stored = sum(
            int(sz.get("stored_kj", 0))
            for sz in settlement_zones.values()
            if isinstance(sz, dict)
        )
        total_stored_kj = max(total_stored_kj, saved_stored)
    grid_cap_kj = grid.get("capacity_kj", 0)
    if grid_cap_kj == 0 and total_stored_kj > 0:
        grid_cap_kj = max(10000, total_stored_kj)
    clock = report.get("clock") or {}
    return {
        "year": clock.get("year", 1),
        "season": clock.get("season", "spring"),
        "day": clock.get("day", 1),
        "days_total": clock.get("days", 0),
        "elapsed_moves": report.get("elapsed_moves", world.get("elapsed_moves", 0)),
        "overmaps_reached": len(overmaps),
        "zones_visited": len(visited_ids),
        "base_constructed_tiles": base_constructed_tiles,
        "doors_toggled": doors_toggled,
        "grid_capacity_kj": grid_cap_kj,
        "grid_stored_kj": total_stored_kj,
        "farm_plots": farm_plots,
        "companions_recruited": companions,
        "npcs_seen": len(npcs),
        "vehicle_count": len(vehicles),
        "vehicle_frames": veh_frames,
        "vehicle_parts": veh_parts,
        "vehicle_decks": veh_decks,
        "vehicle_cargo_items": cargo_items,
        "hp": report.get("hp", 0),
        "active_zone": report.get("active_zone", ""),
        "save_size_kb": round(len(raw) / 1024.0, 2),
        "loot_zones_count": len(loot_zones),
    }


def reload_and_report(crt: Path, data_dir: Path, save_path: Path, work_dir: Path, lang: str) -> tuple[dict[str, Any], float]:
    tmp_out = work_dir / ".reload-check.json"
    proc, reload_ms = run_cmd(
        [str(crt), "--data-dir", str(data_dir), "--lang", lang, "--load", str(save_path), "--replay", ".", "--save", str(tmp_out)],
        cwd=work_dir,
        timeout=180,
    )
    tmp_out.unlink(missing_ok=True)
    return json.loads(proc.stdout), round(reload_ms, 1)


def init_campaign(
    crt: Path,
    data_dir: Path,
    save_path: Path,
    work_dir: Path,
    seed: int,
    lang: str,
    season_days: int,
    profession: str,
) -> None:
    save_path.parent.mkdir(parents=True, exist_ok=True)
    run_cmd(
        [
            str(crt),
            "--data-dir",
            str(data_dir),
            "--lang",
            lang,
            "--campaign",
            "--seed",
            str(seed),
            "--profession",
            profession,
            "--season-days",
            str(season_days),
            "--start-day",
            "0",
            "--start-hour",
            "9",
            "--wandering-hordes",
            "--random-npcs",
            "--world-option",
            "CITY_SIZE=8",
            "--replay",
            ".",
            "--save",
            str(save_path),
        ],
        cwd=work_dir,
    )


WEB_SHOT_MJS = r"""
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createRequire } from 'node:module';
import { mkdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

const cfg = JSON.parse(process.argv[2]);
const { chromium } = createRequire(import.meta.url)(cfg.playwrightDir);
mkdirSync(cfg.outDir, { recursive: true });

async function waitFor(fn, label, timeoutMs = 30000) {
  const deadline = Date.now() + timeoutMs;
  while (!fn()) {
    if (Date.now() > deadline) throw new Error(`timeout waiting for ${label}`);
    await sleep(50);
  }
}

const browser = await chromium.launch({
  headless: true,
  chromiumSandbox: process.env.CRT_CHROMIUM_NO_SANDBOX !== '1',
  args: ['--disable-background-networking'],
});
try {
  const child = spawn(
    resolve(cfg.crt),
    ['--web', '127.0.0.1:0', '--data-dir', resolve(cfg.dataDir), '--lang', cfg.lang, '--load', resolve(cfg.save)],
    { cwd: cfg.workDir, stdio: ['ignore', 'ignore', 'pipe'] },
  );
  const stopped = once(child, 'close');
  let log = '';
  child.stderr.on('data', c => { log = (log + c).slice(-4096); });
  let context;
  try {
    const re = /listening on (http:\/\/127\.0\.0\.1:\d+)/;
    await waitFor(() => re.test(log) || child.exitCode !== null, 'startup');
    const origin = log.match(re)?.[1];
    if (!origin) throw new Error(`no listener: ${log}`);
    context = await browser.newContext({
      viewport: { width: 1536, height: 960 },
      locale: cfg.lang === 'ko' ? 'ko-KR' : 'en-US',
      serviceWorkers: 'block',
    });
    await context.route('**/*', r => new URL(r.request().url()).origin === origin ? r.continue() : r.abort());
    const page = await context.newPage();
    const consoleErrors = [];
    page.on('console', m => { if (m.type() === 'error') consoleErrors.push(m.text()); });
    page.on('pageerror', e => consoleErrors.push(String(e)));
    const snaps = [];
    page.on('websocket', ws => ws.on('framereceived', f => {
      try { const msg = JSON.parse(f.payload); if (msg.snapshot) snaps.push(msg.snapshot); } catch {}
    }));
    await page.goto(origin, { waitUntil: 'domcontentloaded' });
    await waitFor(() => snaps.length > 0 && snaps.at(-1).hud, 'hud');
    await sleep(1200);
    const shots = {};
    const shot = async (name) => {
      const p = join(cfg.outDir, `${cfg.tag}-${name}.png`);
      await page.screenshot({ path: p, fullPage: false });
      shots[name] = p;
    };
    const sendKey = async (k, pred) => {
      const before = snaps.length;
      await page.keyboard.press(k);
      await waitFor(() => snaps.length > before && (!pred || pred(snaps.at(-1))), `key ${k}`, 6000).catch(() => {});
      await sleep(300);
    };
    const closeAll = async () => {
      for (let i = 0; i < 3 && snaps.at(-1)?.mode !== 'move'; i++) {
        await page.keyboard.press('Escape');
        await sleep(180);
      }
    };
    await shot('hud');
    await sendKey('m', s => s.mode === 'overmap');
    await shot('overmap');
    await closeAll();
    // Web BN keymap binds '^' to vehicle control (classic '$') and '*' to construct.
    await sendKey('^', s => s.mode === 'vehicle');
    await shot('vehicle');
    await closeAll();
    await sendKey('*', s => s.mode === 'homestead');
    await shot('construct');
    await closeAll();
    console.log(JSON.stringify({ shots, consoleErrors }));
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGTERM');
    const timer = setTimeout(() => child.kill('SIGKILL'), 8000);
    try { await stopped; } finally {
      clearTimeout(timer);
      if (context) await context.close();
    }
  }
} finally {
  await browser.close();
}
"""


def capture_screenshots(
    crt: Path,
    data_dir: Path,
    save_path: Path,
    out_dir: Path,
    tag: str,
    lang: str,
    playwright_dir: str,
    work_dir: Path,
) -> dict[str, Any]:
    script = work_dir / "pioneer-shots.mjs"
    script.write_text(WEB_SHOT_MJS, encoding="utf-8")
    cfg = {
        "crt": str(crt),
        "dataDir": str(data_dir),
        "save": str(save_path),
        "outDir": str(out_dir),
        "tag": tag,
        "lang": lang,
        "playwrightDir": playwright_dir,
        "workDir": str(work_dir),
    }
    proc, _ = run_cmd(["node", str(script), json.dumps(cfg)], cwd=work_dir, timeout=180)
    return json.loads(proc.stdout)


def run_one_epoch(args: argparse.Namespace, epoch: int, release: str) -> dict[str, Any]:
    state_dir: Path = args.state_dir.resolve()
    save_path = state_dir / "campaign.json"
    backup_dir = state_dir / "backups"
    epochs_jsonl = state_dir / "epochs.jsonl"
    data_dir: Path = args.data_dir.resolve()
    crt: Path = args.crt.resolve()

    with tempfile.TemporaryDirectory(prefix="crt-pioneer-") as tmp:
        work_dir = Path(tmp)
        if not save_path.exists():
            init_campaign(crt, data_dir, save_path, work_dir, args.seed, args.lang, args.season_days, args.profession)

        pre_report, pre_reload_ms = reload_and_report(crt, data_dir, save_path, work_dir, args.lang)
        anomalies: list[str] = []
        actions_log: dict[str, Any] = {}

        with CrtWebSession(crt, data_dir, work_dir, save_path, args.lang) as sess:
            # First equip a nearby melee weapon on Epoch 1 so the pioneer fights effectively.
            if epoch == 1:
                actions_log["equipped_weapon"] = sess.equip_starting_weapon(pre_report.get("item_instances") or [])

            # If recovering from injuries, bandage/heal and avoid charging deeper into tough zombies.
            if _extract_hp(sess.snap) < 60:
                sess.back()
                sess.key("f")
                sess.back()
                actions_log["tried_bandage"] = True

            # Axis B (NPC & Base): interact with nearby NPCs in current zone, then inspect/build/till base.
            npcs = [n for n in (pre_report.get("npcs") or []) if n.get("zone") == pre_report.get("active_zone")]
            npc_ops: dict[str, int] = {"opened": 0, "talk_tries": 0, "accept_tries": 0, "persuade_tries": 0, "follow_tries": 0, "work_tries": 0}
            if npcs and _extract_hp(sess.snap) >= 45:
                pos = npcs[0].get("position") or {}
                if "x" in pos and "y" in pos:
                    if sess.walk_toward((int(pos["x"]), int(pos["y"])), max_steps=60):
                        npc_ops = sess.probe_community_npc()
            actions_log["npc"] = npc_ops
            actions_log["homestead"] = sess.probe_homestead_ops()

            # Axis A (Vehicle & Fleet): walk to nearest vehicle in current zone and probe engineering/cabling/driving.
            cur_zone = sess.scene.zone
            vehs = sorted(
                [
                    v
                    for v in (pre_report.get("vehicles") or [])
                    if isinstance(v, dict) and v.get("origin") and v.get("zone") == cur_zone
                ],
                key=lambda v: abs(int(v["origin"]["x"]) - sess.scene.player[0]) + abs(int(v["origin"]["y"]) - sess.scene.player[1]),
            )
            veh_ops: dict[str, int] = {"opened": 0, "repair_tries": 0, "install_tries": 0, "charge_tries": 0, "cable_tries": 0, "drive_tries": 0}
            # Clear immediate doorway/yard threats, then navigate to the vehicle.
            actions_log["vehicle_walk_ok"] = False
            if vehs:
                orig = vehs[0]["origin"]
                reached = sess.walk_toward((int(orig["x"]), int(orig["y"])), max_steps=160)
                actions_log["vehicle_walk_ok"] = reached
                actions_log["pos_after_vehicle"] = list(sess.scene.player)
                if reached:
                    veh_ops = sess.probe_vehicle_ops()
            actions_log["vehicle"] = veh_ops

            # Axis C (Frontier Exploration): when injured, retreat to a visited safe exit;
            # otherwise prefer unvisited exits so expeditions expand outward continuously.
            exits = pre_report.get("exits") or []
            if _extract_hp(sess.snap) < 55:
                visited_exits = [e for e in exits if e.get("visited")]
                pool = visited_exits or exits
            else:
                unvisited = [e for e in exits if not e.get("visited")]
                pool = unvisited or exits
            crossed = False
            if pool and sess.is_alive():
                chosen = pool[(epoch - 1) % len(pool)]
                direction = str(chosen.get("direction", ""))
                ex_pos = chosen.get("position") or []
                if len(ex_pos) == 2:
                    start_zone = sess.scene.zone
                    if direction:
                        sess.walk_to_exit_via_overmap(direction)
                    if sess.scene.zone == start_zone and sess.is_alive():
                        sess.walk_toward((int(ex_pos[0]), int(ex_pos[1])), max_steps=260, allow_adjacent=False)
                        dir_step = {"north": (0, -1), "south": (0, 1), "east": (1, 0), "west": (-1, 0)}.get(direction)
                        if dir_step and sess.scene.zone == start_zone:
                            sess.step_dir(*dir_step)
                    crossed = sess.scene.zone != start_zone
                    actions_log["exit_target"] = {
                        "direction": direction,
                        "region": chosen.get("region"),
                        "crossed": crossed,
                        "arrived_zone": sess.scene.zone,
                        "pos_after_exit": list(sess.scene.player),
                    }

            # Advance time by ~1 season (or --epoch-days) in real verified rest cycles.
            days_advanced = sess.rest_days(args.epoch_days, season_days=args.season_days) if sess.is_alive() else 0
            actions_log["days_advanced"] = days_advanced
            actions_log["final_pos"] = list(sess.scene.player)
            actions_log["alive"] = sess.is_alive()
            save_ms = round(sess.save(), 1) if sess.is_alive() else 0.0
            if not sess.is_alive():
                anomalies.append("pioneer_died_save_skipped")
            turn_ms = round(sum(sess.turn_samples_ms) / max(1, len(sess.turn_samples_ms)), 2)
            anomalies.extend(sess.anomalies)
            if sess.refusals:
                uniq = sorted(set(sess.refusals))
                actions_log["refusals_sample"] = uniq[:10]

        post_report, reload_ms = reload_and_report(crt, data_dir, save_path, work_dir, args.lang)
        metrics = inspect_world_checkpoint(save_path, post_report)
        save_rolling_backup(save_path, backup_dir, epoch=epoch, keep=args.max_backups)

        shot_info: dict[str, Any] = {}
        if args.screenshot_dir:
            shot_dir = args.screenshot_dir.resolve()
            shot_info = capture_screenshots(
                crt, data_dir, save_path, shot_dir, f"pioneer-e{epoch:03d}", args.lang, args.playwright_dir, work_dir
            )
            for err in shot_info.get("consoleErrors") or []:
                anomalies.append(f"web_console:{err[:120]}")

        row = {
            "epoch": epoch,
            "release": release,
            **metrics,
            "save_ms": save_ms,
            "reload_ms": reload_ms,
            "pre_reload_ms": pre_reload_ms,
            "turn_ms": turn_ms,
            "anomalies": anomalies,
            "actions": actions_log,
            "shots": shot_info.get("shots", {}),
        }
        epochs_jsonl.parent.mkdir(parents=True, exist_ok=True)
        with epochs_jsonl.open("a", encoding="utf-8") as fh:
            fh.write(json.dumps(row, ensure_ascii=False) + "\n")
        (state_dir / "latest-report.json").write_text(
            json.dumps(row, indent=2, ensure_ascii=False), encoding="utf-8"
        )
        return row


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--crt", type=Path, default=ROOT / "target" / "debug" / "crt")
    parser.add_argument("--data-dir", type=Path, default=DEFAULT_DATA_DIR)
    parser.add_argument("--state-dir", type=Path, required=True)
    parser.add_argument("--screenshot-dir", type=Path, default=None)
    parser.add_argument("--playwright-dir", default=DEFAULT_PLAYWRIGHT)
    parser.add_argument("--epochs", type=int, default=1, help="Number of epochs to run (0 = unbounded loop).")
    parser.add_argument("--epoch-days", type=int, default=91, help="In-game days to advance per epoch (~1 season).")
    parser.add_argument("--season-days", type=int, default=91)
    parser.add_argument("--seed", type=int, default=2026)
    parser.add_argument("--lang", default="ko")
    parser.add_argument("--profession", default="mechanic")
    parser.add_argument("--max-backups", type=int, default=DEFAULT_MAX_BACKUPS)
    args = parser.parse_args()

    crt = args.crt.resolve()
    if not crt.is_file():
        print(f"error: crt binary not found: {crt}", file=sys.stderr)
        return 2

    release = crt_version(crt)
    epochs_jsonl = args.state_dir.resolve() / "epochs.jsonl"
    epoch = next_epoch_number(epochs_jsonl)
    ran = 0
    while args.epochs == 0 or ran < args.epochs:
        row = run_one_epoch(args, epoch, release)
        print(json.dumps(row, ensure_ascii=False), flush=True)
        epoch += 1
        ran += 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
