#!/usr/bin/env python3
"""Portable side-by-side playtest harness for Cataclysm: Bright Nights vs CRT.

Drives real compiled CBN (`cataclysm-bn` curses PTY and `cataclysm-bn-tiles`
under `xvfb-run`), real CRT (`crt` PTY and `crt --web` via Playwright), and live
CBN-to-CRT save imports (`--import-bn-world`), capturing ANSI screen frames,
side-by-side PNG comparisons, and parity-matrix JSONL entries.

All paths are supplied via CLI flags or environment variables:
  CBN_BIN            Path to `cataclysm-bn` (curses binary)
  CBN_TILES_BIN      Path to `cataclysm-bn-tiles` (SDL2 tiles binary)
  CRT_BIN            Path to `crt` binary
  BASE_PATH          BN base directory containing `data/` and `gfx/`
  WORK_DIR           Writable scratch directory for isolated user/config dirs
  CRT_PLAYWRIGHT_DIR Path to `playwright` or `playwright-core` package

Isolation guarantee: every CBN invocation sets `--basepath`, `--userdir`,
`--configdir`, `--dont-debugmsg`, and overrides `HOME`, `XDG_CONFIG_HOME`,
`XDG_DATA_HOME`, `XDG_CACHE_HOME` inside `WORK_DIR`.
"""

from __future__ import annotations

import argparse
import fcntl
import json
import os
import pty
import re
import select
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time
import unicodedata
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

KEY_MAP: dict[str, bytes] = {
    "ENTER": b"\r",
    "RETURN": b"\r",
    "ESC": b"\x1b",
    "TAB": b"\t",
    "BTAB": b"\x1b[Z",
    "SPACE": b" ",
    "BS": b"\x7f",
    "BACKSPACE": b"\x7f",
    "DEL": b"\x1b[3~",
    "UP": b"\x1b[A",
    "DOWN": b"\x1b[B",
    "RIGHT": b"\x1b[C",
    "LEFT": b"\x1b[D",
    "HOME": b"\x1b[H",
    "END": b"\x1b[F",
    "PGUP": b"\x1b[5~",
    "PGDN": b"\x1b[6~",
    "F1": b"\x1bOP",
    "F2": b"\x1bOQ",
    "F3": b"\x1bOR",
    "F4": b"\x1bOS",
    "F5": b"\x1b[15~",
    "F6": b"\x1b[17~",
    "F7": b"\x1b[18~",
    "F8": b"\x1b[19~",
    "F9": b"\x1b[20~",
    "F10": b"\x1b[21~",
    "F11": b"\x1b[23~",
    "F12": b"\x1b[24~",
}

ACS_MAP = {
    "q": "─",
    "x": "│",
    "l": "┌",
    "k": "┐",
    "m": "└",
    "j": "┘",
    "t": "├",
    "u": "┤",
    "w": "┬",
    "v": "┴",
    "n": "┼",
    "a": "▒",
    "f": "°",
    "g": "±",
    "`": "◆",
    "~": "·",
}

ANSI_16 = [
    (12, 12, 12),
    (204, 51, 51),
    (51, 187, 85),
    (204, 153, 51),
    (68, 119, 221),
    (187, 85, 187),
    (51, 187, 204),
    (204, 204, 204),
    (102, 102, 102),
    (255, 85, 85),
    (85, 255, 119),
    (255, 238, 85),
    (102, 153, 255),
    (255, 119, 255),
    (85, 255, 255),
    (255, 255, 255),
]

TOKEN_RE = re.compile(r"<([^<>]+)>")
CSI_RE = re.compile(rb"\x1b\[([0-9;?:>]*)([@A-Za-z~`])")
OSC_RE = re.compile(rb"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)")
CHARSET_RE = re.compile(rb"\x1b([()*+])([0-9A-Za-z])")

DEFAULT_FG = (224, 224, 224)
DEFAULT_BG = (12, 14, 18)


def trailing_slash(path: Path) -> str:
    text = str(path.resolve())
    return text if text.endswith("/") else text + "/"


def xterm_color(idx: int) -> tuple[int, int, int]:
    if 0 <= idx < 16:
        return ANSI_16[idx]
    if 16 <= idx < 232:
        v = idx - 16
        levels = [0, 95, 135, 175, 215, 255]
        return (levels[v // 36], levels[(v // 6) % 6], levels[v % 6])
    gray = 8 + (idx - 232) * 10
    return (gray, gray, gray)


def encode_key_tokens(spec: str) -> list[bytes]:
    """Encode literal text plus <TOKEN> escapes into atomic per-key byte sequences."""
    tokens: list[bytes] = []
    pos = 0
    for match in TOKEN_RE.finditer(spec):
        if match.start() > pos:
            for ch in spec[pos : match.start()]:
                tokens.append(ch.encode("utf-8"))
        token = match.group(1).upper()
        if token in KEY_MAP:
            tokens.append(KEY_MAP[token])
        elif token.startswith("CTRL-") and len(token) == 6:
            ch = ord(token[5])
            if 64 <= ch <= 95:
                tokens.append(bytes([ch - 64]))
            else:
                raise ValueError(f"unsupported control key: <{match.group(1)}>")
        else:
            raise ValueError(f"unknown key token: <{match.group(1)}>")
        pos = match.end()
    if pos < len(spec):
        for ch in spec[pos:]:
            tokens.append(ch.encode("utf-8"))
    return tokens


@dataclass
class Cell:
    ch: str = " "
    fg: tuple[int, int, int] = DEFAULT_FG
    bg: tuple[int, int, int] = DEFAULT_BG
    bold: bool = False
    reverse: bool = False
    wide_cont: bool = False


class AnsiScreen:
    """Compact terminal screen emulator supporting CSI cursor moves, SGR, and CJK."""

    def __init__(self, cols: int, rows: int) -> None:
        self.cols = cols
        self.rows = rows
        self.r = 0
        self.c = 0
        self.fg = DEFAULT_FG
        self.bg = DEFAULT_BG
        self.bold = False
        self.reverse = False
        self.acs = False
        self.saved = (0, 0)
        self.grid = self._blank_grid()
        self._pending = bytearray()

    def _blank_grid(self) -> list[list[Cell]]:
        return [[Cell() for _ in range(self.cols)] for _ in range(self.rows)]

    def _reset_sgr(self) -> None:
        self.fg = DEFAULT_FG
        self.bg = DEFAULT_BG
        self.bold = False
        self.reverse = False

    def _apply_sgr(self, params: list[int]) -> None:
        if not params:
            self._reset_sgr()
            return
        i = 0
        while i < len(params):
            p = params[i]
            if p == 0:
                self._reset_sgr()
            elif p == 1:
                self.bold = True
            elif p == 7:
                self.reverse = True
            elif p == 22:
                self.bold = False
            elif p == 27:
                self.reverse = False
            elif 30 <= p <= 37:
                self.fg = ANSI_16[(p - 30) + (8 if self.bold else 0)]
            elif p == 39:
                self.fg = DEFAULT_FG
            elif 40 <= p <= 47:
                self.bg = ANSI_16[p - 40]
            elif p == 49:
                self.bg = DEFAULT_BG
            elif 90 <= p <= 97:
                self.fg = ANSI_16[p - 90 + 8]
            elif 100 <= p <= 107:
                self.bg = ANSI_16[p - 100 + 8]
            elif p in (38, 48) and i + 1 < len(params):
                mode = params[i + 1]
                target_fg = p == 38
                if mode == 5 and i + 2 < len(params):
                    col = xterm_color(params[i + 2])
                    if target_fg:
                        self.fg = col
                    else:
                        self.bg = col
                    i += 2
                elif mode == 2 and i + 4 < len(params):
                    col = (params[i + 2], params[i + 3], params[i + 4])
                    if target_fg:
                        self.fg = col
                    else:
                        self.bg = col
                    i += 4
            i += 1

    def _scroll_up(self, lines: int = 1) -> None:
        for _ in range(max(1, lines)):
            self.grid.pop(0)
            self.grid.append([Cell() for _ in range(self.cols)])

    def _put_char(self, ch: str) -> None:
        if self.acs and ch in ACS_MAP:
            ch = ACS_MAP[ch]
        width = 2 if unicodedata.east_asian_width(ch) in "WF" else 1
        if self.c >= self.cols:
            self.c = 0
            self.r += 1
        if self.r >= self.rows:
            self._scroll_up(1)
            self.r = self.rows - 1
        if width == 2 and self.c + 1 >= self.cols:
            self.grid[self.r][self.c] = Cell()
            self.c = 0
            self.r += 1
            if self.r >= self.rows:
                self._scroll_up(1)
                self.r = self.rows - 1
        self.grid[self.r][self.c] = Cell(
            ch=ch, fg=self.fg, bg=self.bg, bold=self.bold, reverse=self.reverse
        )
        if width == 2:
            self.grid[self.r][self.c + 1] = Cell(
                ch="", fg=self.fg, bg=self.bg, bold=self.bold, reverse=self.reverse, wide_cont=True
            )
            self.c += 2
        else:
            self.c += 1

    def _handle_csi(self, raw_params: bytes, final: bytes) -> None:
        text = raw_params.decode("ascii", "ignore")
        private = text.startswith("?")
        cleaned = text.lstrip("?:>")
        nums = [int(x) if x.isdigit() else 0 for x in cleaned.split(";")] if cleaned else []
        n0 = nums[0] if nums else 0
        if private:
            if final in (b"h", b"l") and any(v in (47, 1047, 1049) for v in nums):
                if final == b"h":
                    self.grid = self._blank_grid()
                    self.r = self.c = 0
            return
        if final in (b"H", b"f"):
            row = (nums[0] if len(nums) >= 1 and nums[0] else 1) - 1
            col = (nums[1] if len(nums) >= 2 and nums[1] else 1) - 1
            self.r = max(0, min(self.rows - 1, row))
            self.c = max(0, min(self.cols - 1, col))
        elif final == b"A":
            self.r = max(0, self.r - (n0 or 1))
        elif final == b"B":
            self.r = min(self.rows - 1, self.r + (n0 or 1))
        elif final == b"C":
            self.c = min(self.cols - 1, self.c + (n0 or 1))
        elif final == b"D":
            self.c = max(0, self.c - (n0 or 1))
        elif final == b"G":
            self.c = max(0, min(self.cols - 1, (n0 or 1) - 1))
        elif final == b"d":
            self.r = max(0, min(self.rows - 1, (n0 or 1) - 1))
        elif final == b"J":
            if n0 in (2, 3):
                self.grid = self._blank_grid()
                self.r = self.c = 0
            elif n0 == 0:
                for c in range(self.c, self.cols):
                    self.grid[self.r][c] = Cell()
                for r in range(self.r + 1, self.rows):
                    self.grid[r] = [Cell() for _ in range(self.cols)]
            elif n0 == 1:
                for r in range(0, self.r):
                    self.grid[r] = [Cell() for _ in range(self.cols)]
                for c in range(0, self.c + 1):
                    self.grid[self.r][c] = Cell()
        elif final == b"K":
            if n0 == 0:
                for c in range(self.c, self.cols):
                    self.grid[self.r][c] = Cell()
            elif n0 == 1:
                for c in range(0, self.c + 1):
                    self.grid[self.r][c] = Cell()
            elif n0 == 2:
                self.grid[self.r] = [Cell() for _ in range(self.cols)]
        elif final == b"m":
            self._apply_sgr(nums)
        elif final == b"S":
            self._scroll_up(n0 or 1)
        elif final == b"s":
            self.saved = (self.r, self.c)
        elif final == b"u":
            self.r, self.c = self.saved
        elif final == b"@":
            count = n0 or 1
            for _ in range(count):
                self.grid[self.r].insert(self.c, Cell())
                self.grid[self.r].pop()
        elif final == b"P":
            count = n0 or 1
            for _ in range(count):
                if self.c < self.cols:
                    self.grid[self.r].pop(self.c)
                    self.grid[self.r].append(Cell())

    def feed(self, chunk: bytes) -> None:
        data = bytes(self._pending) + chunk
        self._pending.clear()
        i = 0
        n = len(data)
        while i < n:
            b = data[i]
            if b == 0x1B:
                if i + 1 >= n:
                    self._pending.extend(data[i:])
                    return
                nxt = data[i + 1]
                if nxt == ord("["):
                    m = CSI_RE.match(data, i)
                    if not m:
                        if n - i < 32:
                            self._pending.extend(data[i:])
                            return
                        i += 2
                        continue
                    self._handle_csi(m.group(1), m.group(2))
                    i = m.end()
                    continue
                if nxt == ord("]"):
                    m = OSC_RE.match(data, i)
                    if not m:
                        if n - i < 256:
                            self._pending.extend(data[i:])
                            return
                        i += 2
                        continue
                    i = m.end()
                    continue
                if nxt in b"()*+":
                    m = CHARSET_RE.match(data, i)
                    if not m:
                        self._pending.extend(data[i:])
                        return
                    if m.group(1) == b"(":
                        self.acs = m.group(2) == b"0"
                    i = m.end()
                    continue
                i += 2
                continue
            if b == 0x0D:
                self.c = 0
            elif b == 0x0A:
                self.r += 1
                if self.r >= self.rows:
                    self._scroll_up(1)
                    self.r = self.rows - 1
            elif b == 0x08:
                self.c = max(0, self.c - 1)
            elif b == 0x09:
                self.c = min(self.cols - 1, ((self.c // 8) + 1) * 8)
            elif b == 0x0E:
                self.acs = True
            elif b == 0x0F:
                self.acs = False
            elif b < 0x20:
                pass
            else:
                if b < 0x80:
                    self._put_char(chr(b))
                else:
                    if b & 0xE0 == 0xC0:
                        need = 2
                    elif b & 0xF0 == 0xE0:
                        need = 3
                    elif b & 0xF8 == 0xF0:
                        need = 4
                    else:
                        i += 1
                        continue
                    if i + need > n:
                        self._pending.extend(data[i:])
                        return
                    ch = data[i : i + need].decode("utf-8", "replace")
                    self._put_char(ch)
                    i += need
                    continue
            i += 1

    def lines(self) -> list[str]:
        return [
            "".join(cell.ch for cell in row if not cell.wide_cont).rstrip()
            for row in self.grid
        ]

    def text(self) -> str:
        return "\n".join(self.lines())

    def render_png(self, path: Path, title: str | None = None, font_path: str | None = None) -> bool:
        try:
            from PIL import Image, ImageDraw, ImageFont
        except ImportError:
            return False
        cell_w, cell_h = 9, 17
        pad = 10
        header_h = 26 if title else 0
        img = Image.new(
            "RGB",
            (self.cols * cell_w + pad * 2, self.rows * cell_h + pad * 2 + header_h),
            DEFAULT_BG,
        )
        draw = ImageDraw.Draw(img)
        font = None
        candidates = [
            font_path,
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansMonoCJKkr-Regular.otf",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        ]
        for cand in candidates:
            if cand and Path(cand).is_file():
                try:
                    font = ImageFont.truetype(cand, 14)
                    break
                except OSError:
                    continue
        if font is None:
            font = ImageFont.load_default()
        if title:
            draw.rectangle((0, 0, img.width, header_h), fill=(26, 32, 42))
            draw.text((pad, 5), title, fill=(230, 238, 250), font=font)
        for r, row in enumerate(self.grid):
            y = header_h + pad + r * cell_h
            for c, cell in enumerate(row):
                if cell.wide_cont:
                    continue
                x = pad + c * cell_w
                w = cell_w * (2 if unicodedata.east_asian_width(cell.ch) in "WF" else 1)
                fg, bg = (cell.bg, cell.fg) if cell.reverse else (cell.fg, cell.bg)
                if bg != DEFAULT_BG:
                    draw.rectangle((x, y, x + w, y + cell_h), fill=bg)
                if cell.ch != " ":
                    draw.text((x, y + 1), cell.ch, fill=fg, font=font)
        path.parent.mkdir(parents=True, exist_ok=True)
        img.save(path)
        return True


def kill_group(proc: subprocess.Popen[Any]) -> None:
    if proc.poll() is not None:
        return
    try:
        os.killpg(proc.pid, signal.SIGTERM)
    except ProcessLookupError:
        return
    try:
        proc.wait(timeout=3)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        proc.wait(timeout=3)


def isolated_cbn_dirs(work_dir: Path, reset: bool = False) -> tuple[Path, Path, Path]:
    if reset and work_dir.exists():
        shutil.rmtree(work_dir)
    user_dir = work_dir / "userdir"
    cfg_dir = work_dir / "config"
    home_dir = work_dir / "home"
    for p in (user_dir, cfg_dir, home_dir / "config", home_dir / "share", home_dir / "cache"):
        p.mkdir(parents=True, exist_ok=True)
    return user_dir, cfg_dir, home_dir


def write_cbn_options(cfg_dir: Path, options: dict[str, Any]) -> None:
    opts_path = cfg_dir / "options.json"
    existing: list[dict[str, Any]] = []
    if opts_path.is_file():
        try:
            existing = json.loads(opts_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            existing = []
    by_name = {row["name"]: row for row in existing if isinstance(row, dict) and "name" in row}
    for name, val in options.items():
        by_name[name] = {"info": "harness", "default": str(val), "name": name, "value": str(val)}
    opts_path.write_text(json.dumps(list(by_name.values()), indent=2) + "\n", encoding="utf-8")


def cbn_env(home_dir: Path, lang: str = "en") -> dict[str, str]:
    locale = "ko_KR.UTF-8" if lang == "ko" else "C.UTF-8"
    return dict(
        os.environ,
        TERM="xterm-256color",
        LANG=locale,
        LC_ALL=locale,
        NCURSES_NO_UTF8_ACS="1",
        SDL_AUDIODRIVER="dummy",
        HOME=str(home_dir),
        XDG_CONFIG_HOME=str(home_dir / "config"),
        XDG_DATA_HOME=str(home_dir / "share"),
        XDG_CACHE_HOME=str(home_dir / "cache"),
    )


def ensure_isolated(base_path: Path, work_dir: Path) -> None:
    base_r = base_path.resolve()
    work_r = work_dir.resolve()
    if work_r == base_r or base_r in work_r.parents:
        raise ValueError(f"WORK_DIR ({work_r}) must not be inside BASE_PATH ({base_r})")


@dataclass
class PtySession:
    cmd: list[str]
    env: dict[str, str]
    cwd: Path
    cols: int = 120
    rows: int = 36
    stderr_log: Path | None = None
    screen: AnsiScreen = field(init=False)
    master: int = field(init=False)
    proc: subprocess.Popen[bytes] = field(init=False)
    _errf: Any = field(init=False, default=None)

    def __enter__(self) -> PtySession:
        self.screen = AnsiScreen(self.cols, self.rows)
        master, slave = pty.openpty()
        self.master = master
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", self.rows, self.cols, 0, 0))
        stderr_target: Any = subprocess.DEVNULL
        if self.stderr_log is not None:
            self.stderr_log.parent.mkdir(parents=True, exist_ok=True)
            self._errf = open(self.stderr_log, "wb")
            stderr_target = self._errf
        self.proc = subprocess.Popen(
            self.cmd,
            stdin=slave,
            stdout=slave,
            stderr=stderr_target,
            cwd=self.cwd,
            env=self.env,
            start_new_session=True,
        )
        os.close(slave)
        return self

    def __exit__(self, *_: Any) -> None:
        kill_group(self.proc)
        try:
            os.close(self.master)
        except OSError:
            pass
        if self._errf is not None:
            self._errf.close()

    def drain(self, timeout: float = 10.0, settle: float = 0.6, expect: str | None = None) -> str:
        t0 = time.monotonic()
        last_rx = t0
        got_any = False
        while time.monotonic() - t0 < timeout:
            r, _, _ = select.select([self.master], [], [], 0.15)
            if r:
                try:
                    data = os.read(self.master, 65536)
                except OSError:
                    break
                if not data:
                    break
                self.screen.feed(data)
                got_any = True
                last_rx = time.monotonic()
            else:
                if self.proc.poll() is not None:
                    break
                txt = self.screen.text()
                if expect is not None and expect in txt and time.monotonic() - last_rx >= settle:
                    return txt
                if expect is None and got_any and time.monotonic() - last_rx >= settle:
                    return txt
        return self.screen.text()

    def send(self, key_spec: str, delay: float = 0.08) -> None:
        tokens = encode_key_tokens(key_spec)
        for tok in tokens:
            if self.proc.poll() is not None:
                break
            os.write(self.master, tok)
            if delay > 0:
                time.sleep(delay)

    def run_steps(
        self,
        steps: list[dict[str, Any]],
        out_dir: Path | None = None,
        title_prefix: str = "session",
    ) -> list[dict[str, Any]]:
        frames: list[dict[str, Any]] = []
        for idx, step in enumerate(steps):
            label = str(step.get("label", f"step-{idx:02d}"))
            keys = step.get("keys", "")
            delay = float(step.get("delay", 0.06))
            wait_s = float(step.get("timeout", 15.0))
            settle = float(step.get("settle", 0.7))
            expect = step.get("expect")
            if keys:
                self.send(str(keys), delay=delay)
            text = self.drain(timeout=wait_s, settle=settle, expect=expect)
            matched = (expect is None) or (expect in text)
            row: dict[str, Any] = {
                "index": idx,
                "label": label,
                "keys": keys,
                "expect": expect,
                "matched": matched,
                "exit_code": self.proc.poll(),
                "text": text,
            }
            if out_dir is not None:
                out_dir.mkdir(parents=True, exist_ok=True)
                safe = re.sub(r"[^A-Za-z0-9._-]+", "_", label)
                txt_path = out_dir / f"{idx:02d}_{safe}.txt"
                txt_path.write_text(text + "\n", encoding="utf-8")
                row["txt"] = str(txt_path)
                if step.get("png"):
                    png_path = out_dir / f"{idx:02d}_{safe}.png"
                    if self.screen.render_png(png_path, title=f"{title_prefix}: {label}"):
                        row["png"] = str(png_path)
            frames.append(row)
        return frames


def resolve_path(cli_val: str | None, env_key: str, required: bool = True) -> Path | None:
    raw = cli_val or os.environ.get(env_key)
    if not raw:
        if required:
            raise SystemExit(f"Missing required path: pass flag or set {env_key}")
        return None
    return Path(raw).expanduser()


def cmd_cbn_pty(args: argparse.Namespace) -> int:
    cbn = resolve_path(args.cbn, "CBN_BIN")
    base = resolve_path(args.base, "BASE_PATH")
    work = resolve_path(args.work, "WORK_DIR")
    assert cbn and base and work
    ensure_isolated(base, work)
    user_dir, cfg_dir, home_dir = isolated_cbn_dirs(work, reset=args.reset_work)
    opts: dict[str, Any] = {"USE_LANG": "ko_KR" if args.lang == "ko" else "en_US"}
    if args.options:
        opts.update(json.loads(args.options))
    write_cbn_options(cfg_dir, opts)
    cmd = [
        str(cbn),
        "--basepath",
        trailing_slash(base),
        "--userdir",
        trailing_slash(user_dir),
        "--configdir",
        trailing_slash(cfg_dir),
        "--dont-debugmsg",
    ]
    if args.seed:
        cmd.extend(["--seed", args.seed])
    if args.world:
        cmd.extend(["--world", args.world])
    steps = json.loads(Path(args.steps).read_text(encoding="utf-8")) if args.steps else [
        {"label": "startup", "keys": "", "timeout": args.timeout, "settle": 1.2, "png": bool(args.png)}
    ]
    if args.keys and not args.steps:
        steps.append({"label": "after_keys", "keys": args.keys, "timeout": args.timeout, "settle": 1.0, "png": bool(args.png)})
    out_dir = Path(args.out) if args.out else work / "frames-cbn"
    with PtySession(
        cmd=cmd,
        env=cbn_env(home_dir, lang=args.lang),
        cwd=work,
        cols=args.cols,
        rows=args.rows,
        stderr_log=out_dir / "cbn-stderr.log",
    ) as sess:
        frames = sess.run_steps(steps, out_dir=out_dir, title_prefix="CBN")
        rc = sess.proc.poll()
    if args.checkpoint_out and args.world:
        src = user_dir / "save" / args.world
        if src.is_dir():
            dst = Path(args.checkpoint_out)
            if dst.exists():
                shutil.rmtree(dst)
            shutil.copytree(src, dst)
    summary = {"cmd": cmd, "returncode": rc, "frames": frames, "saves": sorted(p.name for p in (user_dir / "save").glob("*") if p.is_dir())}
    (out_dir / "session.json").write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    if args.print_last and frames:
        print(frames[-1]["text"])
    return 0


def cmd_cbn_tiles(args: argparse.Namespace) -> int:
    cbn_t = resolve_path(args.cbn_tiles, "CBN_TILES_BIN")
    base = resolve_path(args.base, "BASE_PATH")
    work = resolve_path(args.work, "WORK_DIR")
    assert cbn_t and base and work
    ensure_isolated(base, work)
    xvfb_run = shutil.which("xvfb-run")
    importer = shutil.which("import")
    if not xvfb_run or not importer:
        raise SystemExit("cbn-tiles requires xvfb-run and ImageMagick `import`")
    user_dir, cfg_dir, home_dir = isolated_cbn_dirs(work, reset=args.reset_work)
    opts: dict[str, Any] = {"USE_LANG": "ko_KR" if args.lang == "ko" else "en_US", "FULLSCREEN": "no"}
    if args.options:
        opts.update(json.loads(args.options))
    write_cbn_options(cfg_dir, opts)
    out_png = Path(args.out).resolve()
    out_png.parent.mkdir(parents=True, exist_ok=True)
    # Run import inside the same xvfb-run shell so DISPLAY matches and teardown reaps both.
    script = (
        f'"{cbn_t}" --basepath "{trailing_slash(base)}" '
        f'--userdir "{trailing_slash(user_dir)}" '
        f'--configdir "{trailing_slash(cfg_dir)}" --dont-debugmsg '
        + (f'--seed "{args.seed}" ' if args.seed else "")
        + (f'--world "{args.world}" ' if args.world else "")
        + f' >/dev/null 2>"{work / "cbn-tiles-stderr.log"}" & '
        f'PID=$!; sleep {float(args.settle)}; '
        f'"{importer}" -window root "{out_png}"; '
        f'RC=$?; kill -TERM "$PID" 2>/dev/null || true; sleep 1; '
        f'kill -KILL "$PID" 2>/dev/null || true; wait "$PID" 2>/dev/null || true; exit $RC'
    )
    proc = subprocess.Popen(
        [xvfb_run, "-a", "-s", f"-screen 0 {args.size}x24", "bash", "-c", script],
        env=cbn_env(home_dir, lang=args.lang),
        cwd=work,
        start_new_session=True,
    )
    try:
        rc = proc.wait(timeout=max(30, int(float(args.settle)) + 25))
    finally:
        kill_group(proc)
    if rc != 0 or not out_png.is_file():
        raise SystemExit(f"cbn-tiles capture failed (rc={rc})")
    print(str(out_png))
    return 0


def cmd_crt_pty(args: argparse.Namespace) -> int:
    crt = resolve_path(args.crt, "CRT_BIN")
    base = resolve_path(args.base, "BASE_PATH", required=False)
    work = resolve_path(args.work, "WORK_DIR")
    assert crt and work
    work.mkdir(parents=True, exist_ok=True)
    data_dir = Path(args.data_dir) if args.data_dir else ((base / "data" / "json") if base else Path("data/json"))
    cmd = [str(crt), "--data-dir", str(data_dir), "--lang", args.lang]
    if args.save:
        cmd.extend(["--save", args.save])
    if args.autosave:
        cmd.extend(["--autosave", args.autosave])
    if args.extra:
        cmd.extend(args.extra)
    steps = json.loads(Path(args.steps).read_text(encoding="utf-8")) if args.steps else [
        {"label": "startup", "keys": "", "timeout": args.timeout, "settle": 1.0, "png": bool(args.png)}
    ]
    if args.keys and not args.steps:
        steps.append({"label": "after_keys", "keys": args.keys, "timeout": args.timeout, "settle": 0.9, "png": bool(args.png)})
    out_dir = Path(args.out) if args.out else work / "frames-crt"
    env = dict(os.environ, TERM="xterm-256color", LANG="ko_KR.UTF-8" if args.lang == "ko" else "C.UTF-8")
    with PtySession(
        cmd=cmd,
        env=env,
        cwd=work,
        cols=args.cols,
        rows=args.rows,
        stderr_log=out_dir / "crt-stderr.log",
    ) as sess:
        frames = sess.run_steps(steps, out_dir=out_dir, title_prefix="CRT")
        rc = sess.proc.poll()
    summary = {"cmd": cmd, "returncode": rc, "frames": frames}
    (out_dir / "session.json").write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    if args.print_last and frames:
        print(frames[-1]["text"])
    return 0


def cmd_crt_web(args: argparse.Namespace) -> int:
    crt = resolve_path(args.crt, "CRT_BIN")
    base = resolve_path(args.base, "BASE_PATH", required=False)
    work = resolve_path(args.work, "WORK_DIR")
    pw = resolve_path(args.playwright_dir, "CRT_PLAYWRIGHT_DIR")
    assert crt and work and pw
    work.mkdir(parents=True, exist_ok=True)
    data_dir = Path(args.data_dir) if args.data_dir else ((base / "data" / "json") if base else Path("data/json"))
    out_dir = Path(args.out) if args.out else work / "web-crt"
    out_dir.mkdir(parents=True, exist_ok=True)
    w_s, h_s = args.viewport.lower().split("x", 1)
    crt_args = ["--web", "127.0.0.1:0", "--data-dir", str(data_dir), "--lang", args.lang]
    if args.save:
        crt_args.extend(["--save", args.save])
    if args.import_bn_world:
        src = Path(args.import_bn_world).resolve()
        copy_dir = work / f"bn-import-copy-{src.name}"
        if copy_dir.exists():
            shutil.rmtree(copy_dir)
        shutil.copytree(src, copy_dir)
        crt_args.extend(["--import-bn-world", str(copy_dir)])
    if args.extra:
        crt_args.extend(args.extra)
    cfg = {
        "crt": str(crt.resolve()),
        "crtArgs": crt_args,
        "cwd": str(work.resolve()),
        "playwrightDir": str(pw.resolve()),
        "width": int(w_s),
        "height": int(h_s),
        "locale": "ko-KR" if args.lang == "ko" else "en-US",
        "keys": args.keys_list or [],
        "screenshot": str((out_dir / "screen.png").resolve()),
        "outJson": str((out_dir / "web-report.json").resolve()),
    }
    mjs = r"""
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
const cfg = JSON.parse(process.argv[1]);
const req = createRequire(import.meta.url);
const pwMod = req(cfg.playwrightDir);
const chromium = pwMod.chromium;
const child = spawn(cfg.crt, cfg.crtArgs, { cwd: cfg.cwd, stdio: ['ignore', 'ignore', 'pipe'] });
const stopped = once(child, 'close');
let log = '';
child.stderr.on('data', c => { log = (log + c).slice(-8192); });
let browser;
try {
  const re = /listening on (http:\/\/127\.0\.0\.1:\d+)/;
  const deadline = Date.now() + 40000;
  while (!re.test(log) && child.exitCode === null && Date.now() < deadline) {
    await new Promise(r => setTimeout(r, 80));
  }
  const m = log.match(re);
  if (!m) throw new Error('CRT web failed to start: ' + log);
  const origin = m[1];
  browser = await chromium.launch({ headless: true, args: ['--no-sandbox', '--disable-background-networking'] });
  const ctx = await browser.newContext({ viewport: { width: cfg.width, height: cfg.height }, locale: cfg.locale });
  const page = await ctx.newPage();
  const errors = [];
  page.on('pageerror', e => errors.push('PAGEERR: ' + e.message));
  page.on('console', msg => { if (msg.type() === 'error') errors.push('CONSOLE: ' + msg.text()); });
  await page.goto(origin, { waitUntil: 'domcontentloaded' });
  await page.waitForTimeout(2500);
  for (const k of cfg.keys) {
    await page.keyboard.press(k);
    await page.waitForTimeout(300);
  }
  await page.waitForTimeout(600);
  await page.screenshot({ path: cfg.screenshot });
  const state = await page.evaluate(() => ({
    title: document.title,
    url: location.href,
    sidebar: document.querySelector('#sidebar')?.innerText ?? '',
    bodyText: document.body.innerText.slice(0, 4000),
    modals: [...document.querySelectorAll('dialog[open], .modal, [role="dialog"]')].map(el => el.innerText.slice(0, 1200)),
  }));
  writeFileSync(cfg.outJson, JSON.stringify({ origin, errors, stderr: log, state, screenshot: cfg.screenshot }, null, 2) + '\n');
  await ctx.close();
} finally {
  if (browser) await browser.close();
  if (child.exitCode === null && child.signalCode === null) child.kill('SIGTERM');
  const timer = setTimeout(() => child.kill('SIGKILL'), 6000);
  try { await stopped; } finally { clearTimeout(timer); }
}
"""
    proc = subprocess.run(["node", "--input-type=module", "-e", mjs, json.dumps(cfg)], check=False)
    return proc.returncode


def cmd_import_check(args: argparse.Namespace) -> int:
    crt = resolve_path(args.crt, "CRT_BIN")
    base = resolve_path(args.base, "BASE_PATH", required=False)
    work = resolve_path(args.work, "WORK_DIR")
    assert crt and work
    work.mkdir(parents=True, exist_ok=True)
    data_dir = Path(args.data_dir) if args.data_dir else ((base / "data" / "json") if base else Path("data/json"))
    src = Path(args.cbn_world).resolve()
    if src.is_dir():
        world_dir = src
        savs = sorted(world_dir.glob("*.sav"))
        if not savs:
            raise SystemExit(f"No .sav file found in CBN world dir: {world_dir}")
        sav_rel = savs[0].name
    elif src.is_file():
        world_dir = src.parent
        sav_rel = src.name
    else:
        raise SystemExit(f"CBN world/save path not found: {src}")
    with tempfile.TemporaryDirectory(dir=work, prefix="import-") as tmp:
        td = Path(tmp)
        copy_dir = td / world_dir.name
        shutil.copytree(world_dir, copy_dir)
        copy_sav = copy_dir / sav_rel
        slot = Path(args.slot_out).resolve() if args.slot_out else (work / f"imported-{world_dir.name}.json")
        cmd = [str(crt), "--data-dir", str(data_dir), "--lang", args.lang, "--import-bn-world", str(copy_sav), "--save", str(slot)]
        if args.replay is not None:
            cmd.extend(["--replay", args.replay])
        proc = subprocess.run(cmd, cwd=td, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=180)
        result: dict[str, Any] = {
            "cmd": cmd,
            "returncode": proc.returncode,
            "stdout": proc.stdout[-4000:],
            "stderr": proc.stderr[-4000:],
            "slot_exists": slot.is_file(),
        }
        if slot.is_file():
            raw = json.loads(slot.read_text(encoding="utf-8"))
            state = raw.get("game", {}).get("state", {})
            world = state.get("world", {})
            player = world.get("player", {})
            result["summary"] = {
                "bytes": slot.stat().st_size,
                "wave": world.get("wave"),
                "elapsed_moves": world.get("elapsed_moves"),
                "player_pos": player.get("pos"),
                "player_hp": player.get("hp"),
                "inv_count": len(player.get("inventory", [])),
                "zones": len(world.get("zones", [])),
            }
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 0 if proc.returncode == 0 else proc.returncode


def cmd_stitch(args: argparse.Namespace) -> int:
    from PIL import Image, ImageDraw, ImageFont

    left = Image.open(args.left).convert("RGB")
    right = Image.open(args.right).convert("RGB")
    h = max(left.height, right.height)
    pad = 12
    header = 34
    canvas = Image.new("RGB", (left.width + right.width + pad * 3, h + header + pad * 2), (18, 22, 28))
    draw = ImageDraw.Draw(canvas)
    try:
        font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf", 18)
    except OSError:
        font = ImageFont.load_default()
    draw.text((pad, 7), args.left_label, fill=(255, 210, 120), font=font)
    draw.text((left.width + pad * 2, 7), args.right_label, fill=(130, 225, 255), font=font)
    canvas.paste(left, (pad, header + pad))
    canvas.paste(right, (left.width + pad * 2, header + pad))
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    canvas.save(out)
    print(str(out))
    return 0


def cmd_append_matrix(args: argparse.Namespace) -> int:
    entry = json.loads(args.entry)
    required = {"id", "round", "domain", "title", "verdict"}
    missing = required - set(entry.keys())
    if missing:
        raise SystemExit(f"matrix entry missing keys: {sorted(missing)}")
    if entry["verdict"] not in {"match", "intentional", "diff", "bug"}:
        raise SystemExit(f"invalid verdict: {entry['verdict']}")
    path = Path(args.matrix)
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "a", encoding="utf-8") as fh:
        fh.write(json.dumps(entry, ensure_ascii=False) + "\n")
    return 0


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description="Side-by-side CBN vs CRT playtest harness")
    sub = p.add_subparsers(dest="cmd", required=True)

    c1 = sub.add_parser("cbn-pty", help="Drive real cataclysm-bn in an isolated PTY")
    c1.add_argument("--cbn")
    c1.add_argument("--base")
    c1.add_argument("--work")
    c1.add_argument("--reset-work", action="store_true")
    c1.add_argument("--lang", default="en", choices=("en", "ko"))
    c1.add_argument("--seed")
    c1.add_argument("--world")
    c1.add_argument("--options", help="JSON dict merged into isolated options.json")
    c1.add_argument("--cols", type=int, default=120)
    c1.add_argument("--rows", type=int, default=36)
    c1.add_argument("--steps", help="JSON list of {label,keys,expect,timeout,settle,delay,png}")
    c1.add_argument("--keys", help="Optional key sequence after startup")
    c1.add_argument("--timeout", type=float, default=25.0)
    c1.add_argument("--out")
    c1.add_argument("--checkpoint-out")
    c1.add_argument("--png", action="store_true")
    c1.add_argument("--print-last", action="store_true")
    c1.set_defaults(func=cmd_cbn_pty)

    c2 = sub.add_parser("cbn-tiles", help="Capture cataclysm-bn-tiles under xvfb-run")
    c2.add_argument("--cbn-tiles")
    c2.add_argument("--base")
    c2.add_argument("--work")
    c2.add_argument("--reset-work", action="store_true")
    c2.add_argument("--lang", default="en", choices=("en", "ko"))
    c2.add_argument("--seed")
    c2.add_argument("--world")
    c2.add_argument("--options")
    c2.add_argument("--size", default="1280x800")
    c2.add_argument("--settle", type=float, default=12.0)
    c2.add_argument("--out", required=True)
    c2.set_defaults(func=cmd_cbn_tiles)

    c3 = sub.add_parser("crt-pty", help="Drive real crt terminal client in a PTY")
    c3.add_argument("--crt")
    c3.add_argument("--base")
    c3.add_argument("--data-dir")
    c3.add_argument("--work")
    c3.add_argument("--lang", default="en", choices=("en", "ko"))
    c3.add_argument("--save")
    c3.add_argument("--autosave")
    c3.add_argument("--cols", type=int, default=120)
    c3.add_argument("--rows", type=int, default=36)
    c3.add_argument("--steps")
    c3.add_argument("--keys")
    c3.add_argument("--timeout", type=float, default=15.0)
    c3.add_argument("--out")
    c3.add_argument("--png", action="store_true")
    c3.add_argument("--print-last", action="store_true")
    c3.add_argument("extra", nargs=argparse.REMAINDER)
    c3.set_defaults(func=cmd_crt_pty)

    c4 = sub.add_parser("crt-web", help="Drive crt --web in headless Chromium via Playwright")
    c4.add_argument("--crt")
    c4.add_argument("--base")
    c4.add_argument("--data-dir")
    c4.add_argument("--work")
    c4.add_argument("--playwright-dir")
    c4.add_argument("--lang", default="en", choices=("en", "ko"))
    c4.add_argument("--viewport", default="1280x800")
    c4.add_argument("--save")
    c4.add_argument("--import-bn-world")
    c4.add_argument("--key", dest="keys_list", action="append", help="Playwright key.press name")
    c4.add_argument("--out")
    c4.add_argument("extra", nargs=argparse.REMAINDER)
    c4.set_defaults(func=cmd_crt_web)

    c5 = sub.add_parser("import-check", help="Import a live CBN world save copy into CRT")
    c5.add_argument("--crt")
    c5.add_argument("--base")
    c5.add_argument("--data-dir")
    c5.add_argument("--work")
    c5.add_argument("--lang", default="en", choices=("en", "ko"))
    c5.add_argument("--cbn-world", required=True)
    c5.add_argument("--slot-out")
    c5.add_argument("--replay")
    c5.set_defaults(func=cmd_import_check)

    c6 = sub.add_parser("stitch", help="Stitch two PNG screenshots side-by-side")
    c6.add_argument("--left", required=True)
    c6.add_argument("--right", required=True)
    c6.add_argument("--left-label", default="CBN")
    c6.add_argument("--right-label", default="CRT")
    c6.add_argument("--out", required=True)
    c6.set_defaults(func=cmd_stitch)

    c7 = sub.add_parser("append-matrix", help="Append one JSONL record to parity-matrix.jsonl")
    c7.add_argument("--matrix", required=True)
    c7.add_argument("--entry", required=True)
    c7.set_defaults(func=cmd_append_matrix)

    return p


def main() -> int:
    parser = build_parser()
    args = parser.parse_args()
    if getattr(args, "extra", None) and args.extra[:1] == ["--"]:
        args.extra = args.extra[1:]
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
