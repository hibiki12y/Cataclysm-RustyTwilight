#!/usr/bin/env python3
"""Deterministic multi-year (2-3+ years) campaign harness for Cataclysm: Rusty Twilight.

Drives real `crt --campaign` checkpoints across Year 1 through Year 4+ (default BN
`SEASON_LENGTH = 91` = 364 days/year, plus optional `--season-days 30`), collects save-size,
save-time, fresh-process load-time, and action-log telemetry, and optionally opens Year 2/3/4
saves in `crt --web` via headless Chromium (`playwright-core`) in Korean and English to inspect
calendar, diary, character sheet, overmap, and inventory views and capture screenshots.

Usage:
    python3 crates/scripts/longplay-campaign.py \
        --crt target/debug/crt \
        --season-days 91 \
        --milestones 0,364,500,728,1092,1150 \
        --out-dir /tmp/longplay-run \
        --web-screenshots /path/to/screenshots \
        --playwright-dir /path/to/playwright-core
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
DATA_DIR = ROOT / "data" / "json"
DEFAULT_PLAYWRIGHT = os.environ.get("CRT_PLAYWRIGHT_DIR") or "playwright-core"
MOVES_PER_SECOND = 100
DAY_MOVES = 86_400 * MOVES_PER_SECOND
U32_MAX_MOVES = (1 << 32) - 1
I32_MAX_MOVES = (1 << 31) - 1


def run_cmd(cmd: list[str], cwd: Path, timeout: int = 300) -> tuple[subprocess.CompletedProcess[str], float]:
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
            f"stdout:\n{proc.stdout[-2000:]}\nstderr:\n{proc.stderr[-2000:]}"
        )
    return proc, elapsed_ms


def inspect_checkpoint(path: Path) -> dict[str, Any]:
    raw = path.read_bytes()
    data = json.loads(raw)
    game = data.get("game", {})
    state = game.get("state", {})
    world = state.get("world", {})
    actions = data.get("actions", game.get("actions", ""))
    if not isinstance(actions, str):
        actions = ""
    senses = world.get("senses", {})
    senses_zones = senses.get("zones", {})
    mem_tiles = sum(
        len(z.get("memory", {})) + sum(int(run[1]) for run in z.get("memory_runs", []) if len(run) >= 2)
        for z in senses_zones.values()
    )
    trail_tiles = sum(len(z.get("trail", {})) for z in senses_zones.values())
    sound_count = sum(len(z.get("sounds", [])) for z in senses_zones.values())
    zones = world.get("zones", [])
    ground_items = sum(len(z.get("ground", [])) for z in zones)
    monsters = sum(len(z.get("monsters", [])) for z in zones)
    messages = state.get("messages", {})
    diary = state.get("diary", {})
    stats = world.get("features", {}).get("statistics", {})
    moves = world.get("elapsed_moves", 0)
    return {
        "bytes": len(raw),
        "kb": round(len(raw) / 1024.0, 2),
        "actions_bytes": len(actions.encode("utf-8")) if isinstance(actions, str) else 0,
        "elapsed_moves": moves,
        "gt_i32_max": moves > I32_MAX_MOVES,
        "gt_u32_max": moves > U32_MAX_MOVES,
        "zones_total": len(zones),
        "ground_items": ground_items,
        "monsters": monsters,
        "senses_memory": mem_tiles,
        "senses_trail": trail_tiles,
        "senses_sounds": sound_count,
        "message_count": len(messages.get("rows", [])) if isinstance(messages, dict) else 0,
        "diary_pages": len(diary.get("pages", [])) if isinstance(diary, dict) else 0,
        "stats_keys": len(stats) if isinstance(stats, dict) else 0,
    }


def make_milestone_save(
    crt: Path,
    work_dir: Path,
    start_day: int,
    season_days: int,
    seed: int,
    lang: str,
    save_path: Path,
    replay_keys: str = ".",
) -> tuple[dict[str, Any], float, float]:
    """Create a real `crt --campaign` checkpoint at `start_day`, then reload in a fresh process."""
    create_cmd = [
        str(crt),
        "--data-dir",
        str(DATA_DIR),
        "--lang",
        lang,
        "--campaign",
        "--seed",
        str(seed),
        "--season-days",
        str(season_days),
        "--start-day",
        str(start_day),
        "--start-hour",
        "9",
        "--replay",
        replay_keys,
        "--save",
        str(save_path),
    ]
    proc_create, create_ms = run_cmd(create_cmd, cwd=work_dir)
    report = json.loads(proc_create.stdout) if proc_create.stdout.strip() else {}

    # Fresh-process reload + single wait turn to measure real load + turn latency.
    reload_path = save_path.with_suffix(".reload.json")
    reload_cmd = [
        str(crt),
        "--data-dir",
        str(DATA_DIR),
        "--lang",
        lang,
        "--load",
        str(save_path),
        "--replay",
        ".",
        "--save",
        str(reload_path),
    ]
    _, reload_ms = run_cmd(reload_cmd, cwd=work_dir)
    if reload_path.exists():
        reload_path.unlink()
    return report, round(create_ms, 1), round(reload_ms, 1)


def run_continuous_days(
    crt: Path,
    work_dir: Path,
    season_days: int,
    seed: int,
    days: int,
    save_path: Path,
) -> list[dict[str, Any]]:
    """Advance a single campaign continuously with `~7` (24h wait) replays across `days`."""
    rows: list[dict[str, Any]] = []
    # Initial campaign save.
    _, create_ms, reload_ms = make_milestone_save(
        crt, work_dir, 0, season_days, seed, "en", save_path, replay_keys=".."
    )
    info = inspect_checkpoint(save_path)
    rows.append({"day": 0, "create_ms": create_ms, "reload_ms": reload_ms, "status": "ok", **info})
    for day in range(1, days + 1):
        cmd = [
            str(crt),
            "--data-dir",
            str(DATA_DIR),
            "--lang",
            "en",
            "--load",
            str(save_path),
            "--replay",
            "~7",
            "--save",
            str(save_path),
        ]
        try:
            proc, step_ms = run_cmd(cmd, cwd=work_dir, timeout=120)
            rep = json.loads(proc.stdout) if proc.stdout.strip() else {}
            hp = rep.get("hp")
            phase = rep.get("phase")
            info = inspect_checkpoint(save_path)
            rows.append(
                {
                    "day": day,
                    "step_ms": round(step_ms, 1),
                    "hp": hp,
                    "phase": phase,
                    "status": "alive" if (hp or 0) > 0 else "dead",
                    **info,
                }
            )
            if (hp or 0) <= 0:
                break
        except Exception as exc:
            rows.append({"day": day, "status": "error", "error": str(exc)[:300]})
            break
    return rows


WEB_INSPECT_MJS = r"""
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

const results = [];
const browser = await chromium.launch({
  headless: true,
  chromiumSandbox: process.env.CRT_CHROMIUM_NO_SANDBOX !== '1',
  args: ['--disable-background-networking'],
});

try {
  for (const target of cfg.targets) {
    const child = spawn(
      resolve(cfg.crt),
      ['--web', '127.0.0.1:0', '--data-dir', resolve(cfg.dataDir), '--lang', target.lang, '--load', resolve(target.save)],
      { cwd: cfg.workDir, stdio: ['ignore', 'ignore', 'pipe'] },
    );
    const stopped = once(child, 'close');
    let log = '';
    child.stderr.on('data', chunk => { log = (log + chunk).slice(-4096); });
    let context;
    try {
      const re = /listening on (http:\/\/127\.0\.0\.1:\d+)/;
      await waitFor(() => re.test(log) || child.exitCode !== null, `startup ${target.tag}`);
      const origin = log.match(re)?.[1];
      if (!origin) throw new Error(`no web listener for ${target.tag}: ${log}`);

      context = await browser.newContext({
        viewport: { width: 1536, height: 960 },
        locale: target.lang === 'ko' ? 'ko-KR' : 'en-US',
        serviceWorkers: 'block',
      });
      await context.route('**/*', route =>
        new URL(route.request().url()).origin === origin ? route.continue() : route.abort()
      );
      const page = await context.newPage();
      const consoleErrors = [];
      page.on('console', msg => { if (msg.type() === 'error') consoleErrors.push(msg.text()); });
      page.on('pageerror', err => consoleErrors.push(String(err)));

      const snapshots = [];
      page.on('websocket', ws => {
        ws.on('framereceived', frame => {
          try {
            const msg = JSON.parse(frame.payload);
            if (msg.snapshot) snapshots.push(msg.snapshot);
          } catch {}
        });
      });

      const tLoad = Date.now();
      await page.goto(origin, { waitUntil: 'domcontentloaded' });
      await waitFor(() => snapshots.length > 0 && snapshots.at(-1).hud, `hud ${target.tag}`);
      const loadMs = Date.now() - tLoad;
      // Give the browser a moment to finish drawing the initial HUD and tileset chunks.
      await sleep(1200);

      const envRows = await page.evaluate(() => {
        const box = document.querySelector('#bn-env, .bn-env');
        return box ? box.innerText : '';
      });
      const lastSnap = snapshots.at(-1);
      const hudEnv = lastSnap?.hud?.env ?? null;
      const hudClock = lastSnap?.hud?.clock ?? null;
      const hudApprox = lastSnap?.hud?.approx_clock ?? null;

      const shots = {};
      const shot = async (name) => {
        const p = join(cfg.outDir, `${target.tag}-${name}.png`);
        await page.screenshot({ path: p, fullPage: false });
        shots[name] = p;
      };
      const sendKey = async (key, waitPred = null) => {
        const before = snapshots.length;
        await page.keyboard.press(key);
        await waitFor(
          () => snapshots.length > before && (!waitPred || waitPred(snapshots.at(-1))),
          `key ${key} on ${target.tag}`,
          8000,
        );
        await sleep(250);
        return snapshots.at(-1);
      };
      const closeModal = async () => {
        const cur = snapshots.at(-1);
        if (cur && cur.mode !== 'move') {
          await page.keyboard.press('Escape');
          await waitFor(() => snapshots.at(-1)?.mode === 'move', 'escape to move', 5000).catch(() => {});
          await sleep(150);
        }
      };

      // 1. Main HUD view.
      await shot('hud');

      // 2. Wait / Rest panel (~).
      let waitText = '';
      try {
        await sendKey('~', s => s.mode === 'rest');
        waitText = await page.evaluate(() => document.querySelector('#list-modal, .viewport-modal, .panel-overlay, #rest-panel')?.innerText ?? document.body.innerText.slice(0, 600));
        await shot('wait');
      } catch (e) {
        waitText = `ERR:${e.message}`;
      }
      await closeModal();

      // 3. Character sheet (@).
      let charText = '';
      try {
        await sendKey('@', s => s.mode === 'character');
        charText = await page.evaluate(() => document.querySelector('#list-modal, .viewport-modal, .panel-overlay')?.innerText ?? document.body.innerText.slice(0, 600));
        await shot('character');
      } catch (e) {
        charText = `ERR:${e.message}`;
      }
      await closeModal();

      // 4. Overmap (m).
      let overmapText = '';
      try {
        await sendKey('m', s => s.mode === 'overmap');
        overmapText = await page.evaluate(() => document.querySelector('#list-modal, .viewport-modal, .overmap, .panel-overlay')?.innerText ?? document.body.innerText.slice(0, 600));
        await shot('overmap');
      } catch (e) {
        overmapText = `ERR:${e.message}`;
      }
      await closeModal();

      // 5. Inventory (i -> mode 'carried' in campaign or 'inventory' in scenario).
      let invText = '';
      try {
        await sendKey('i', s => s.mode === 'carried' || s.mode === 'inventory');
        invText = await page.evaluate(() => document.querySelector('#list-modal, .viewport-modal, .panel-overlay')?.innerText ?? document.body.innerText.slice(0, 600));
        await shot('inventory');
      } catch (e) {
        invText = `ERR:${e.message}`;
      }
      await closeModal();

      // 6. Diary panel (Actions menu -> Info -> Diary) + create a dated page on Year 3 / Year 4.
      let diaryText = '';
      try {
        await page.evaluate(() => document.querySelector('#btn-actions')?.click());
        await waitFor(
          () => true,
          'actions click',
          1000,
        );
        await page.locator('#action-menu-modal .action-menu-row').first().waitFor({ state: 'visible', timeout: 3000 }).catch(async () => {
          await page.keyboard.press('Enter');
          await page.locator('#action-menu-modal .action-menu-row').first().waitFor({ state: 'visible', timeout: 5000 });
        });
        const directDiary = page.locator('#action-menu-modal .action-menu-row').filter({ hasText: target.lang === 'ko' ? /일지/ : /Diary/ }).first();
        if (await directDiary.count() > 0) {
          await directDiary.click({ timeout: 5000 });
        } else {
          const infoBtn = page.locator('#action-menu-modal .action-menu-row').filter({ hasText: target.lang === 'ko' ? /정보/ : /Info/ }).first();
          await infoBtn.click({ timeout: 5000 });
          await sleep(250);
          const diaryBtn = page.locator('#action-menu-modal .action-menu-row').filter({ hasText: target.lang === 'ko' ? /일지/ : /Diary/ }).first();
          await diaryBtn.click({ timeout: 5000 });
        }
        await waitFor(() => snapshots.at(-1)?.list?.id === 'diary', 'diary panel open', 5000);
        await sleep(200);
        await sendKey('n', s => s.list?.id === 'diary' && (s.list?.rows?.length ?? 0) > 0);
        diaryText = await page.evaluate(() => document.querySelector('#list-modal, .viewport-modal')?.innerText ?? '');
        await shot('diary');
      } catch (e) {
        const dump = await page.evaluate(() => ({
          mode: document.querySelector('#action-menu-modal')?.hidden,
          menuText: document.querySelector('#action-menu-modal')?.innerText?.slice(0, 200) ?? '',
          btns: [...document.querySelectorAll('button')].map(b => b.id || b.innerText.trim()).filter(Boolean).slice(0, 20),
        })).catch(() => ({}));
        diaryText = `ERR:${e.message} DUMP:${JSON.stringify(dump)}`;
      }
      await closeModal();

      results.push({
        tag: target.tag,
        lang: target.lang,
        loadMs,
        consoleErrors,
        hudEnv,
        hudClock,
        hudApprox,
        envRows: envRows.trim(),
        waitHead: waitText.trim().slice(0, 240),
        charHead: charText.trim().slice(0, 160),
        overmapHead: overmapText.trim().slice(0, 160),
        invHead: invText.trim().slice(0, 160),
        diaryHead: diaryText.trim().slice(0, 240),
        shots,
      });
    } finally {
      if (child.exitCode === null && child.signalCode === null) child.kill('SIGTERM');
      const timer = setTimeout(() => child.kill('SIGKILL'), 8000);
      try { await stopped; } finally {
        clearTimeout(timer);
        if (context) await context.close();
      }
    }
  }
} finally {
  await browser.close();
}

console.log(JSON.stringify(results, null, 2));
"""


def run_web_inspection(
    crt: Path,
    work_dir: Path,
    targets: list[dict[str, str]],
    out_dir: Path,
    playwright_dir: str,
) -> list[dict[str, Any]]:
    script_path = work_dir / "longplay-web-inspect.mjs"
    script_path.write_text(WEB_INSPECT_MJS, encoding="utf-8")
    cfg = {
        "crt": str(crt),
        "dataDir": str(DATA_DIR),
        "workDir": str(work_dir),
        "outDir": str(out_dir),
        "playwrightDir": playwright_dir,
        "targets": targets,
    }
    proc, _ = run_cmd(["node", str(script_path), json.dumps(cfg)], cwd=work_dir, timeout=240)
    return json.loads(proc.stdout)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--crt", type=Path, default=ROOT / "target" / "debug" / "crt")
    parser.add_argument("--season-days", type=int, default=91)
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--milestones", default="0,364,500,728,1092,1150")
    parser.add_argument("--continuous-days", type=int, default=0)
    parser.add_argument("--out-dir", type=Path, default=None)
    parser.add_argument("--web-screenshots", type=Path, default=None)
    parser.add_argument("--web-days", default="728,1092")
    parser.add_argument("--playwright-dir", default=DEFAULT_PLAYWRIGHT)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()

    crt = args.crt.resolve()
    if not crt.is_file():
        print(f"error: crt binary not found at {crt}", file=sys.stderr)
        return 2

    milestones = [int(x.strip()) for x in args.milestones.split(",") if x.strip()]
    web_days = {int(x.strip()) for x in args.web_days.split(",") if x.strip()}

    owns_dir = args.out_dir is None
    out_dir = args.out_dir.resolve() if args.out_dir else Path(tempfile.mkdtemp(prefix="crt-longplay-"))
    out_dir.mkdir(parents=True, exist_ok=True)
    try:
        milestone_rows = []
        web_targets = []
        for day in milestones:
            save_path = out_dir / f"s{args.season_days}-d{day}.json"
            report, create_ms, reload_ms = make_milestone_save(
                crt, out_dir, day, args.season_days, args.seed, "en", save_path
            )
            info = inspect_checkpoint(save_path)
            year = day // (4 * args.season_days) + 1
            row = {
                "day": day,
                "expected_year": year,
                "create_ms": create_ms,
                "reload_ms": reload_ms,
                "hp": report.get("hp"),
                "active_zone": report.get("active_zone"),
                **info,
            }
            milestone_rows.append(row)
            if args.web_screenshots and day in web_days:
                for lang in ("ko", "en"):
                    web_targets.append(
                        {
                            "tag": f"s{args.season_days}-y{year}-d{day}-{lang}",
                            "lang": lang,
                            "save": str(save_path),
                        }
                    )

        continuous_rows = []
        if args.continuous_days > 0:
            cont_save = out_dir / f"s{args.season_days}-continuous.json"
            continuous_rows = run_continuous_days(
                crt, out_dir, args.season_days, args.seed, args.continuous_days, cont_save
            )

        web_results = []
        if args.web_screenshots and web_targets:
            web_results = run_web_inspection(
                crt, out_dir, web_targets, args.web_screenshots.resolve(), args.playwright_dir
            )

        summary = {
            "season_days": args.season_days,
            "seed": args.seed,
            "milestones": milestone_rows,
            "continuous": continuous_rows,
            "web": web_results,
        }
        (out_dir / "summary.json").write_text(json.dumps(summary, indent=2, ensure_ascii=False), encoding="utf-8")
        print(json.dumps(summary, indent=2, ensure_ascii=False))
        return 0
    finally:
        if owns_dir and not args.keep:
            shutil.rmtree(out_dir, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
