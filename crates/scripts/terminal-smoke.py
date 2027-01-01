#!/usr/bin/env python3
"""Check the real terminal client in English and Korean on Linux.

Build with cargo build --release --locked --bin crt, then run
python3 crates/scripts/terminal-smoke.py [--jobs N] from the checkout. All
worlds, checkpoints and settings stay in a temporary directory. --jobs (-j)
sets how many cases play at once (default: usable CPUs, at most 16).
"""

import argparse
import fcntl
import json
import os
import re
import runpy
import select
import struct
import subprocess
import sys
import termios
import threading
import time
import traceback
import unicodedata
from concurrent.futures import ThreadPoolExecutor, wait
from functools import partial
from pathlib import Path
from tempfile import TemporaryDirectory

UP, DOWN, F1 = "\x1b[A", "\x1b[B", "\x1bOP"
CLEAR = b"\x1b[2J"


def truck(demo, folder):
    """Pack a mask, two medicines and enough power to block one unpleasant dose."""
    demo["food_truck"](folder)
    source = folder / "test.sav"
    header, body = source.read_text().split("\n", 1)
    save = json.loads(body)
    save["player"].update(
        inv=[
            demo["item"]("antifungal", charges=5),
            demo["item"]("fungicide", charges=400),
            demo["item"]("mask_gas", charges=5),
        ],
        my_bionics=[
            {"id": "bio_power_storage"},
            {"id": "bio_taste_blocker", "powered": True},
        ],
        power_level="15001 J",
        max_power_level="100 kJ",
    )
    source.write_text(header + "\n" + json.dumps(save) + "\n")


def frame(fd, key, footer, cols, rows):
    """Wait for a new clear and its footer, even if reads split an escape or Hangul."""
    if key:
        os.write(fd, key.encode())
    deadline = time.monotonic() + (10 if key else 120)
    raw = bytearray()
    while True:
        left = deadline - time.monotonic()
        if left <= 0 or not select.select([fd], [], [], left)[0]:
            break
        try:
            data = os.read(fd, 65536)
        except OSError:
            break
        if not data:
            break
        raw.extend(data)
        _, clear, page = raw.rpartition(CLEAR)
        if clear and footer.encode() in page:
            text = re.sub(rb"\x1b\[[0-9;]*m", b"", page).decode().replace("\r", "")
            lines = text.split("\n")
            # These screens contain ASCII, precomposed Hangul and single-cell symbols.
            widths = [
                sum(1 + (unicodedata.east_asian_width(c) in "WF") for c in line)
                for line in lines
            ]
            if len(lines) > rows or max(widths) > cols:
                raise RuntimeError(f"{cols}x{rows} overflow after {key!r}\n{text}")
            return text
    raise RuntimeError(
        f"missing {footer!r} after {key!r}\n{raw.decode(errors='replace')}"
    )


def assert_refused(press, tr, key, before, error):
    """Check that a refused key adds only the r-14 notice on row 3."""
    notice = tr("지금은 할 수 없습니다.", "You cannot do that now.")
    screen = press(key, notice)
    got, want = screen.splitlines(), before.splitlines()
    if (
        len(got) < 3
        or got[2].strip() != notice
        or got[:2] + got[3:] != want[:2] + want[3:]
    ):
        raise RuntimeError(f"{error}\n{screen}")


def prepare_mask(press, tr):
    """A packed mask can be prepared once. Its filter still needs to be worn."""
    prepare = tr("필터 준비", "Prepare filter")
    press(";", tr("소지품", "CARRIED"))
    before = press(
        "4",
        "> #4",
        tr("가스 마스크", "gas mask"),
        "5/100",
        tr("A 필터 준비", "A prepare filter"),
    )
    if press("\x1b[D") != before:
        raise RuntimeError("left arrow prepared a gas mask")
    press(F1, "A    " + prepare, menu=True)
    press(F1)
    press("A", tr("마스크를 착용하세요.", "Wear the mask for protection."))
    press(";")
    active = press(
        "4",
        "5/100",
        tr("착용 시 작동", "Wear to use"),
        tr("흡수 0/100", "Absorbed 0/100"),
    )
    assert_refused(
        press,
        tr,
        "a",
        active,
        "the prepared filter still offers activation",
    )
    if prepare in press(F1, menu=True):
        raise RuntimeError("the prepared filter still offers activation")
    press(F1)
    press("\x1b")


def drive_truck(press, tr, save, before):
    """Keep navigation free and commit only the dose and mask preparation."""
    name = tr("푸드 트럭", "Food Truck")
    drive = press("$", name, tr("J 냉장·냉동", "J coolers"), "0/45 W")
    # The arrows drive, which a survivor outside the truck cannot do.
    blocked = tr("위치·차량 상태", "Check position, vehicle state")
    for key in [UP, DOWN]:
        press(key, name, "0/45 W", blocked)
    coolers = press("j", "> 1   #3", tr("J/K 선택", "J/K select"))
    press(DOWN, "> 2   #5", tr("소형 냉동고", "minifreezer"))
    if press(UP) != coolers:
        raise RuntimeError("up did not return to the first cooler")
    press(F1, tr("행동 선택", "CHOOSE AN ACTION"), "1/2", menu=True)
    press(DOWN, "2/2", ">   G", menu=True)
    if press("\r") != drive:
        raise RuntimeError("Enter did not return to the drive controls")
    press("\x1b")
    if save() != before:
        raise RuntimeError("browsing the parked truck changed the checkpoint")

    morale = tr("의욕 →", "Morale →")
    power = tr("미각 장치 -15000 J", "Taste CBM -15000 J")
    press(";", tr("소지품", "CARRIED"))
    if morale in press(DOWN, "> #2", tr("항진균제", "antifungal"), "×5"):
        raise RuntimeError("antifungal inherited the fungicide forecast")
    press(
        DOWN,
        "> #3",
        tr("살진균제", "fungicide"),
        "×400",
        power,
        f"{morale} +0",
        tr("각성 -7", "Stim -7"),
    )
    press("!")
    dose = save()
    press(";")
    if power in press("3", "×399", f"{morale} -15"):
        raise RuntimeError("a second dose should have insufficient power")
    # Quit saves the current mode, so close the inventory before comparing.
    press("\x1b")
    if save() != dose:
        raise RuntimeError("inspecting the next dose changed the checkpoint")
    prepare_mask(press, tr)


def report_hunt(press, tr, save, before):
    """Cancel without spending a turn, then confirm and read the exposed lie."""
    press('"')
    inquiry = press("m", "99/100", tr("! 허위 보고", "! lie"))
    press(F1, tr("!    허위 보고 검토", "!    Review false report"), menu=True)
    press(F1)
    preview = press(
        "!",
        tr("성공 확률 50%", "Chance of success 50%"),
        tr("신뢰 -5  평가 -1  분노 +5", "Trust -5  Value -1  Anger +5"),
        tr("M 취소", "M cancel"),
    )
    if press("m") != inquiry:
        raise RuntimeError("cancel did not restore the inquiry")
    press('"')
    if save() != before:
        raise RuntimeError("a cancelled claim changed the checkpoint")
    press('"')
    if press("!") != preview:
        raise RuntimeError("reopening the claim changed the offer")
    exposed = tr("허위 보고 발각", "Lie exposed")
    press("\r", exposed, tr("화술 연습 +7", "Speech practice +7"))
    press('"')
    press(
        "l",
        exposed,
        tr(
            "벌써 좀비 100마리를 잡은건 아닌 것 같은데.",
            "I don't think that was quite a hundred",
        ),
    )
    record = press("m", tr("의뢰 종료", "Assignment closed"), "99/100")
    assert_refused(press, tr, "!", record, "an exposed claim could be repeated")
    press("l", exposed, tr("N 다음 의뢰", "N next mission"))
    # This save has no cabin for the recruit. Keep the offer readable.
    offer = press(
        "n",
        tr("추적자 영입", "Recruit Tracker"),
        tr("목표 지점이 없어", "Target missing"),
    )
    if tr("A    수락", "A    Accept") in press(F1, menu=True):
        raise RuntimeError("a mission with no target could be accepted")
    press(F1)
    press("n", "99/100")
    press("l", exposed)


def recruit_tracker(press, tr, save, before):
    """Show the cabin only between acceptance and the recruit joining."""

    def unmarked(screen):
        if any(label in screen for label in ("*cabin", "OMT", "tracker_gunslinger")):
            raise RuntimeError(f"unexpected tracker location or template\n{screen}")

    unmarked(press("m"))
    press("m")
    press('"')
    unmarked(press("m", tr("추적자 영입", "Recruit tracker")))
    press('"')
    if save() != before:
        raise RuntimeError("inspecting the recruit offer changed the checkpoint")
    press('"')
    unmarked(press("a"))
    press(".")
    badge = tr("배지 의뢰 수락", "Accept badge job")
    press("m", "@*cabin", "OMT (100,100) Z+0", badge)
    press("m")
    press('"')
    press("]", "2/2")
    press("a", tr("보안관보 배지 찾기", "Find Deputy Badge"))
    press(".")
    ready = tr("추적자 합류 · 보고 가능", "Tracker recruited · Report ready")
    unmarked(press("m", ready))
    press("m")
    press('"')
    unmarked(press("m", ready))


def marked_animals(demo, folder):
    """One giver has three independent hunts and two live rescue assignments."""
    kinds = [
        "KILL_HORDE_MASTER",
        "ISHERWOOD_JESSE_1",
        "ISHERWOOD_CLAIRE_3",
        "RESCUE_DOG",
        "KILL_ZOMBIE_MOM",
    ]
    jobs = [
        dict(
            uid=uid,
            type_id="MISSION_" + kind,
            npc_id=2,
            player_id=1,
            status="in_progress",
            deadline=0,
            target=[{8: 101, 11: 102}.get(uid, 100), 100, 0],
        )
        for uid, kind in enumerate(kinds, 7)
    ]
    active = [job["uid"] for job in jobs]
    actors = [
        dict(typeid="mon_" + kind, pos_abs=[x, 2400, 0], mission_id=uid, hp=1, speed=1)
        for kind, x, uid in [
            ("zombie_master", 2409, 7),
            ("wolf", 2405, 8),
            ("wolf", 2407, 8),
            ("cat", 2408, 9),
            ("dog", 2410, 10),
            ("zombie_hunter", 2411, 11),
        ]
    ]
    actors[0]["unique_name"] = "Demonic Soul"
    actors[-1]["unique_name"] = "Tom"
    actors[-2]["friendly"] = -1
    demo["character"](
        folder / "test.sav",
        (2404, 2400, 0),
        monsters=actors,
        turn=43200,
        active_mission=7,
        active_missions=active,
        worn=[demo["item"]("backpack")],
        inv=[demo["item"]("dog_whistle_wood")],
        str_max=12,
        dex_max=12,
        skills={"melee": 6, "unarmed": 6},
    )
    demo["write"](
        folder / "master.gsav", dict(next_mission_id=12, active_missions=jobs)
    )
    demo["neighbor"](folder, 2404, "NC_DOCTOR", missions_assigned=active)
    region = folder / "o.0.0"
    header, body = region.read_text().split("\n", 1)
    data = json.loads(body)
    tile = 100 * 180 + 100
    data["layers"][10] = [
        ["field", tile],
        ["forest", 1],
        ["forest_thick", 1],
        ["house_01_north", 1],
        ["field", 180 * 180 - tile - 3],
    ]
    region.write_text(header + "\n" + json.dumps(data) + "\n")
    for x in [200, 202, 204]:
        demo["submap"](folder, x=x)


def blow_whistle(press, tr, *, dogs):
    """Both a wooden whistle and a quest whistle occupy the second item slot."""
    press(";")
    chosen = press(
        "2",
        tr("개 호루라기", "dog whistle"),
        tr("A 개 호루라기 불기", "A blow dog whistle"),
    )
    if press("\x1b[D") != chosen:
        raise RuntimeError("the left arrow activated a dog whistle")
    press(F1, tr("개 호루라기 불기", "Blow dog whistle"), menu=True)
    press(F1)
    answer = (
        tr(f"호루라기에 반응한 개 {dogs}", f"Dogs responding to whistle {dogs}")
        if dogs
        else tr("호루라기에 반응한 개가 없습니다.", "No dogs responded to the whistle.")
    )
    press("A", answer)


def hunt_wolf(press, tr, save, before):
    """Cycle real slots, kill one marked wolf, then recheck the other hunt."""
    horde = tr("Demonic Soul 처치 0/1", "Kill Demonic Soul 0/1")
    wolves = tr("지정 늑대 처치 0/1", "Kill marked wolf 0/1")
    press("m", "@*forest", "@ OMT (100,100)", horde)
    press("m")
    press('"')
    press("m", horde, "OMT (100,100)")
    press("n", wolves, "OMT (101,100)")
    for label in [
        tr("고양이와 같은 구역", "Cat in this area"),
        tr("개와 같은 구역", "Dog in this area"),
    ]:
        if "OMT" in press("n", label, tr("보고 가능", "Report ready")):
            raise RuntimeError("an animal already present still had a search marker")
    press("n", tr("Tom 처치 0/1", "Kill Tom 0/1"), "OMT (102,100)")
    press('"')
    if save() != before:
        raise RuntimeError("viewing assigned targets changed the checkpoint")
    blow_whistle(press, tr, dogs=1)
    press("d")
    press('"')
    press("m", horde)
    ready = tr("늑대 처치 · 보고 가능", "Wolf killed · Report ready")
    if "OMT" in press("n", ready):
        raise RuntimeError("the completed wolf hunt kept its location")


def accept_dog(press, tr, save, before):
    """The lost dog's house is private until the whistle has been issued."""
    press('"')
    gift = tr("개 호루라기 지급", "Receive a dog whistle")
    if "OMT" in press("m", gift) or "OMT" in press("a", gift):
        raise RuntimeError("the house appeared before acceptance")
    press('"')
    if save() != before:
        raise RuntimeError("inspecting the lost dog offer changed the checkpoint")
    press('"')
    press("a", gift)
    press(".")
    blow_whistle(press, tr, dogs=0)
    house = tr("주택 OMT (116,100) Z+0", "House OMT (116,100) Z+0")
    dog = tr("잃어버린 개 찾기", "Find the lost dog")
    press("m", house, dog)
    press("m")
    press('"')
    press("m", house, dog)


def stair_warning(press, tr, *, up, count):
    """The map gives the count. F1 may list stairs on its second page."""
    direction = (
        tr("] 위층으로", "] upstairs") if up else tr("[ 아래층으로", "[ downstairs")
    )
    warning = tr(f"이 층에 남는 동물 {count}", f"Animals staying on this floor {count}")
    press("m", direction, warning)
    press("m")
    action = (
        tr("위층 · 동물은 남음", "Ascend · animals stay")
        if up
        else tr("아래층 · 동물은 남음", "Descend · animals stay")
    )
    if action not in press(F1, menu=True):
        press("\x1b[C", action, menu=True)
    press(F1)


def whistle_upstairs(press, tr, save, before):
    """Both dogs stay near the giver and can hear us from upstairs."""
    stair_warning(press, tr, up=True, count=2)
    if save() != before:
        raise RuntimeError("inspecting the stair warning changed the checkpoint")
    press("]")
    upstairs = press("m", tr("[ 아래층으로", "[ downstairs"))
    if tr("이 층에 남는 동물", "Animals staying") in upstairs:
        raise RuntimeError("the upstairs map counted dogs on another floor")
    press("m")
    blow_whistle(press, tr, dogs=2)
    for _ in range(4):
        press(".")
    press("[")
    press(
        "m", tr("개와 같은 구역", "Dog in this area"), tr("보고 가능", "Report ready")
    )
    press("m")
    press('"')
    press("u")
    press(".")


def clear_landing(press, tr, save, before):
    """A friendly dog vacates the destination, then stays on that floor."""
    press("]")
    stair_warning(press, tr, up=False, count=1)
    blow_whistle(press, tr, dogs=1)
    press("[")
    press("]")


def train_dog(press, tr, save, before):
    """Inspect the cost, leave without spending a meal, then pause after ten seconds."""
    press("_")
    selected = press("6", "Cedar", tr("+ 훈련", "+ Train"), tr("Y 놀아주기", "Y Play"))
    press(
        "+",
        tr("동물 훈련", "PET TRAINING"),
        tr("생존술 10/3", "Survival 10/3"),
        "3600.00s",
    )
    press(F1, tr("최대 10초", "Up to 10 s"), tr("뒤로", "Back"), menu=True)
    press(F1)
    if press("n") != selected:
        raise RuntimeError("leaving training changed the selected pet")
    press("\x1b")
    if save() != before:
        raise RuntimeError("the preview started pet training")
    press("_")
    press("6")
    press("+")
    press("x", tr("훈련 중단", "Training paused"), "10.00s", "359000")
    press("_")
    press("6", tr("+ 훈련 계속", "+ Resume training"))
    press(
        "+",
        tr("남은 행동력 359000", "Moves left 359000"),
        tr("동물 대기 시간 3590s", "Pet wait time 3590s"),
        "3590.00s",
    )


def finish_training(press, tr, save, before):
    """The last second increases the health limit without healing the dog."""
    press("_")
    press("6", "Cedar", tr("+ 훈련 계속", "+ Resume training"))
    press("+", "HP 30/30", tr("남은 행동력 100", "Moves left 100"), "1.00s")
    press("\r", tr("훈련 성공", "Training succeeded"), tr("최대 HP 36", "Max HP 36"))
    press("_")
    press("6")
    press("+", "HP 30/36", tr("먼저 먹이를 주세요.", "Feed your pet first."))


def finish_bonded_training(press, tr, save, before):
    """A bonded owner with skill five can reach level three with the same dog."""
    press("_")
    press("6", "Cedar", tr("+ 훈련 계속", "+ Resume training"))
    press(
        "+", "HP 30/43", tr("유대 보너스", "Bond bonus"), tr("생존술 5/3", "Survival 5/3")
    )
    press("Y", tr("훈련 성공", "Training succeeded"), tr("최대 HP 51", "Max HP 51"))
    press("_")
    press("6")
    capped = press(
        "+", "HP 30/51", tr("최고 단계에 도달했습니다.", "Maximum level reached.")
    )
    assert_refused(
        press,
        tr,
        "x",
        capped,
        "the dog started another lesson at the maximum level",
    )


def bypass_upstairs(press, tr, save, before):
    """A matching stair signals the threat and goes through on a single key."""
    press("m", tr("] 적 옆으로 상승", "] Ride up past enemy"))
    press("m")
    if save() != before:
        raise RuntimeError("previewing the aligned stair changed the save")
    press("]")


def push_upstairs(press, tr, save, before):
    """The prompt and a refusal cost nothing. Only explicit consent moves the rider."""
    hint = tr("] 적 통과 확인", "] Check landing")
    press("m", hint)
    press("m")
    for cancel in ("n", "\x1b"):
        press(
            "]",
            tr("착지점에 적이 있습니다.", "Hostile on the landing."),
            tr("좀비", "zombie"),
            tr("14 행동력", "14 moves"),
        )
        if save() != before:
            raise RuntimeError("a pending stair prompt was saved as consent")
        press(cancel)
        if save() != before:
            raise RuntimeError("declining the crossing changed the checkpoint")
    press("]", tr("Y 밀고 지나가기", "Y push past"))
    press("y")


def ride_upstairs(press, tr, save, before):
    """The map and mobility panel show opposite keys on each landing."""
    press("m", tr("] 기승 상승", "] Ride up"))
    press("m")
    press("_", "Pip", tr("] 기승 상승", "] Ride up"))
    press("\x1b")
    if save() != before:
        raise RuntimeError("examining the passage moved the mount")
    press("]")
    press("_", "Pip", tr("[ 기승 하강", "[ Ride down"))
    press("\x1b")
    press("[")
    press("m", tr("] 기승 상승", "] Ride up"))
    press("m")


def fly_helicopter(press, tr, save, before):
    """The instruments and the log follow the helicopter from floor to floor."""

    def altitude(floor):
        return tr(f"고도 {floor}", f"Altitude {floor}")

    lift = tr("양력", "Lift")
    press("5", lift, altitude(2))
    press("]", altitude(3), tr("상승시킵니다", "into an ascent"))
    for floor in (2, 1, 0):
        press("[", altitude(floor), tr("하강시킵니다", "into a descent"))
    press("$", "Wasp", lift, tr("< 상승", "< ascend"))
    press("\x1b")


def change_decks(press, tr, save, before):
    """The stairs of a bus lead to its upper deck. The window names the decks."""
    lower, upper = tr("갑판 +0", "Deck +0"), tr("갑판 +1", "Deck +1")
    press("m", tr("] 위층으로", "] upstairs"))
    press("m")
    press("$", "1/2", "Twins · " + lower)
    press("]", "2/2", "Twins · " + upper)
    press("\x1b")
    if save() != before:
        raise RuntimeError("browsing the decks changed the bus")
    press("]", "Z+1")
    press("m", tr("[ 아래층으로", "[ downstairs"))
    press("m")
    press("$", "1/2", "Twins · " + upper)
    press("\x1b")
    press("[", "Z+0")


def blocked_ride(press, tr, save, before, *, ladder):
    """A blocked key must not separate the rider and mount or enter the replay."""
    hint = (
        tr("사다리 앞에서 내리기", "Dismount for ladder")
        if ladder
        else tr("계단 앞에서 내리기", "Dismount for stairs")
    )
    press("m", hint)
    press("m")
    press("]")
    press("_", "Pip", hint, tr("D 내리기", "D dismount"))
    press("\x1b")
    if save() != before:
        raise RuntimeError("a blocked mounted crossing changed the checkpoint")


def companion_actions(press, tr, save, before, *, name):
    """Exercise the actual comma, minus, aim and pause keys at both display sizes."""
    if name.startswith("horse_"):
        press(".")
        save()
        if name in ("horse_melee", "horse_acid"):
            press(".")
        if name == "horse_melee":
            press("?", tr("조준 대상", "Aimed at"), tr("회피 판정", "Dodge roll"))
        else:
            press(
                "?",
                tr("조준 대상", "Aimed at"),
                tr("투사체 경로", "Shot path"),
                tr("탄도 오차", "Shot error"),
            )
        return
    if name in ("mech_wall", "mech_collision"):
        for _ in range(3):
            press("l")
        save()
        press("l")
        press("?", tr("밀려난 위치", "Fling landing"))
        return
    if name in ("mech_card", "bot_card"):
        press("_")
        if name == "bot_card":
            press("2", tr("- 보안 카드", "- Security card"))
            press(
                "-",
                tr("군용 ID 카드", "Military ID card"),
                tr("이 카드를 갖고 있지 않습니다.", "You do not carry this card."),
            )
            press(".", tr("군용 ID 카드가 있어야", "Military ID card required"))
            press("_")
        press("6", tr("- 보안 카드", "- Security card"))
        press(
            "-",
            tr("보안 카드", "SECURITY CARD"),
            tr("산업용 ID 카드", "Industrial ID card"),
            tr("100 행동력", "100 moves"),
        )
        save()
        if name == "bot_card":
            press(".", tr("따라오기 시작합니다", "begins to follow you"))
            return
        press(".", tr("조종석을 열었습니다", "whirs to life"))
        press("_")
        press("6", tr("- 배터리", "- battery"))
        press("-", tr("로봇 배터리", "MECH BATTERY"))
        press(".", tr("배터리를 장착했습니다.", "Mech battery installed."))
        press("_")
        press("6", tr("M 탑승", "M pilot mech"))
        press("m")
        return
    if name == "grocery_pay":
        press("_")
        press("6", tr("- 친선 관계", "- Friendship"))
        press("-", tr("친선 관계", "FRIENDSHIP"), "$17.34", tr("현재 친선   없음", "Friendship lasts   none"))
        press("1")
        press("2", tr("구매   12분   $1.20", "Buy   12 min   $1.20"))
        save()
        press("\x7f", tr("구매   1분   $0.10", "Buy   1 min   $0.10"))
        press("5", tr("구매   15분   $1.50", "Buy   15 min   $1.50"))
        press(".", tr("15분 동안 따라옵니다.", "follows you for 15 min."))
        return
    if name in ("bot_deploy", "bot_hauler"):
        press("_")
        press("6")
        press("-", tr("다시 배치", "To redeploy"))
        press(".", tr("로봇을 껐습니다", "Robot deactivated"))
        hint = tr("A 로봇 배치", "A deploy robot")
        chosen = press(",", hint, "HP 14" if name == "bot_deploy" else "Bolt")
        if press("\x1b[D") != chosen:
            raise RuntimeError("left arrow activated a floor robot")
        press(F1, tr("로봇 배치", "Deploy robot"), menu=True)
        press(F1)
        prompt = tr("로봇을 놓을 방향", "Deploy where?")
        press("a", prompt)
        save()
        press("\x1b")
        press(",", hint)
        press("a", prompt)
        if name == "bot_deploy":
            press("\x1b[D", tr("로봇을 놓을 빈칸이 없습니다", "No free square"))
            press(",", hint, "HP 14")
            press("a", prompt)
            press("\x1b[C", tr("우호 로봇을 배치했습니다", "Friendly robot deployed"), "HP 14")
        else:
            press("2", tr("반려 로봇을 배치했습니다", "Pet robot deployed"), "HP 120")
        return
    if name == "bot_drone":
        press(";")
        chosen = press("2", tr("A 자동 배치", "A auto-deploy"), tr("60행동점", "60 moves"))
        if press("\x1b[D") != chosen:
            raise RuntimeError("left arrow activated a carried drone")
        save()
        press("a", tr("우호 로봇을 배치했습니다", "Friendly robot deployed"), "HP 10")
        return
    if name == "bot_reload":
        for attempt in range(2):
            for key in "_6-":
                press(key)
            if attempt == 0:
                press("]", tr("재장전", "RELOAD"), "40/90", "×80")
                save()
                press(".", tr("장전:", "Reloaded:"), "×50")
            else:
                press("]", tr("이미 가득 찼습니다", "already fully loaded"))
                press(".", tr("이미 가득 찼습니다", "already fully loaded"))
        for key in "_6-":
            press(key)
        press("[", tr("비우기", "UNLOAD"), "×90")
        save()
        press(".", tr("탄약 회수:", "Unloaded:"), "×90")
        return
    if name == "bot_off":
        press("_")
        press("6", tr("- 끄기", "- Turn off"))
        press(
            "-",
            tr("로봇 끄기", "DEACTIVATE"),
            tr("탄약", "Ammo"),
            "×90",
            tr("100 행동력", "100 moves"),
        )
        save()
        press(".", tr("로봇을 껐습니다", "Robot deactivated"))
        press("_")
        press("2", tr("- 끄기", "- Turn off"))
        press(
            "-",
            tr("가방 → 발밑", "Bag → your feet"),
            tr("목줄 → 소지품", "Leash → inventory"),
            tr("500 행동력", "500 moves"),
        )
        press(".", tr("로봇을 껐습니다", "Robot deactivated"))
        return
    if name == "grocery_expire":
        press("_")
        press("6", tr("- 친선 관계", "- Friendship"))
        press("-", tr("현재 친선   10분", "Friendship lasts   10 min"))
        press("_")
        press("_")
        for _ in range(30):
            press(".")
        save()
        press(".")
        press("_")
        press("6")
        press("-", tr("현재 친선   없음", "Friendship lasts   none"))
        press("_")
        press("_")
        return
    if name == "mech_charge":
        press("_", "99701/100000", tr("다음 자가 충전", "Next recharge"), "+200   1s")
        save()
        press("_")
        press(".")
        press("_", "99901/100000", "+99   720s")
        return
    press("_")
    if name == "shear":
        press("x")
        press("_", tr("털 깎기", "SHEARING"), "75 → 50", tr("작업 취소", "cancel work"))
        press(".", tr("양모 ×22", "Wool ×22"))
        return
    press("6")
    if name.startswith("milk_"):
        press(
            ",",
            tr("E 바로 마시기", "E drink now"),
            tr("G 바닥에 붓기", "G pour on ground"),
        )
        if name == "milk_drink":
            press("x")
            save()
            press("_", tr("N 작업 취소", "N cancel work"))
            press("e", tr("갓 짠 젖을 마셨습니다.", "Drank one fresh serving."))
        else:
            if name == "milk_spill":
                press(".", tr("짠 젖을 어떻게", "Choose what to do"))
                press("_")
            press("g", tr("바닥에 붓기", "POUR ON GROUND"), tr("5 발밑", "5 at feet"))
            if name == "milk_pour":
                press(DOWN, tr("부을 위치   2", "Destination   2"))
                press("]", "1/5")
                press("]", "2/5", tr("동물에 남음 3", "Left on animal 3"))
            else:
                press("5", "5/5")
            save()
            n = 2 if name == "milk_pour" else 5
            press(".", tr("바닥에 부은 양", "Poured on ground") + f" ×{n}")
        return
    if name == "milk":
        press(",", tr("착유", "MILKING"), tr("용기 #2", "Container #2"))
        press("]", tr("용기 #3", "Container #3"))
        save()
        press("x")
        press("_", tr("용기 #3", "Container #3"), tr("작업 취소", "cancel work"))
        press(".", tr("착유 ×2", "Milk ×2"))
        return
    press(
        "-", tr("로봇 배터리", "MECH BATTERY"), tr("행동력 소모 없음", "No move cost")
    )
    press(".", tr("배터리를 장착했습니다.", "Mech battery installed."))
    press("_")
    press("6", tr("M 탑승", "M pilot mech"))
    press("m")
    if name == "mech_burst":
        press("*")
        press("m")
        press("6")
        save()
        press(".")
        return
    press("l")
    press("_", tr("탑승형 로봇", "MECH"), "89999/100000")
    press("4")
    press("d")
    press("_")
    press("6")
    press("-", tr("분리해 발밑에 놓기", "remove to your feet"))
    press(".", tr("배터리를 발밑에 놓았습니다.", "Battery placed at your feet."))


def basic_attacks(press):
    """Turn off the techniques of the weapon, which change an exact blow."""
    for key in "@t1.":
        press(key)


def death_effects(press, tr, save, before, *, name):
    """Compare the floor with the pack and read exposure on the destination."""
    if name == "wreck_magazines":
        basic_attacks(press)
    press("d")
    if name == "wreck_magazines":
        wear = tr("손상 218", "wear 218")
        # 100 kg is below four times the capacity, but 65 L fit in no backpack.
        bulky = tr("수납 불가", "No room")

        def magazines(key, *labels):
            page = press(key, *labels, "5.56x45mm", "×1")
            if (
                len(re.findall(r"5\.56x45mm[^\n]*×30", page)) != 2
                or len(re.findall(r"5\.56x45mm[^\n]*×1\b", page)) < 1
                or tr("A 로봇 배치", "A deploy robot") in page
            ):
                raise RuntimeError(f"wrong wreck or magazine rows\n{page}")
            save()
            press(key)

        magazines(",", wear, bulky)
        press("d")
        magazines(",", wear, bulky)
        for key in ",4.,5.,6.":
            press(key)
        magazines(";")
        page = press(",", wear, bulky)
        if "5.56x45mm" in page:
            raise RuntimeError(f"picked magazines still on the floor\n{page}")
        press(",")
    else:
        save()
        press("d")
        symbol = "5" if name == "acid_remains" else "≋"
        press("#", tr("날씨와 노출", "WEATHER & EXPOSURE"), f"{symbol} 3")
        press("#")


def death_spawns(press, tr, save, before, *, name):
    """Inspect both siblings before resuming a second split or an expiry."""
    speed, hp, count = {
        "split_worm": (80, 20, 2),
        "split_blob": (58, 58, 2),
        "split_truce": (25, 25, 2),
        "roach_nest": (50, 10, 3),
    }[name]
    if name == "split_blob":
        basic_attacks(press)
    if name == "split_truce":
        # A step would only change places with the ally. Aim the long weapon
        # at the square beyond it, and the ally in the way takes the blow.
        press("/")
    press("d")
    if name == "split_truce":
        press(".")
    label = tr(f"속도 {speed}", f"Speed {speed}")
    press("@", label, f"{hp} HP", f"1/{count}")
    press("j", label, f"2/{count}")
    save()
    press("@")
    if name == "split_truce":
        for _ in range(7):
            press(".")
        ally = tr("임시 우호", "Temporary ally")
        press(".", ally, "0.27s")
        save()
        if ally in press("."):
            raise RuntimeError("offspring kept an expired truce")
        return
    press("d")
    if name == "split_blob":
        save()
        press("d")
        press("@", "1/3", "24 HP", "58 HP")
        press("@")


def death_bursts(press, tr, save, before, *, name):
    """Read the fire before and after the killing blow, then resume past it."""
    fire = tr("불붙음", "On fire")
    if name == "burning_zombie":
        for _ in range(4):
            press(".", fire)
        save()
        if fire in press("."):
            raise RuntimeError("the zombie still burns after its last tick")
        return
    if name in ("blast_wall", "blast_chain"):
        page = press("d", "≋")
    else:
        message = {
            "fuel_spark": tr("불길에 휩싸였습니다!", "bursts into flames as it dies!"),
            "fuel_fire": tr("폭발하며 불길이 번집니다!", "explodes and spreads fire!"),
        }[name]
        page = press("d", message)
    save()
    if name == "blast_wall":
        press("d")
        press("w")
        return
    after = press(".")
    if name.startswith("fuel_") and message in after:
        raise RuntimeError(f"the next action repeated the report\n{page}")


def robot_pulses(press, tr, save, before, *, name):
    """Read the countdown on the real map, then verify the replacement warning."""
    ally = tr("임시 우호", "Temporary ally")
    if name == "pulse_expiry":
        press(".", ally, "1.00s")
        save()
        page = press(".", tr("적이 조준 중! 엄폐하세요", "Enemy aiming! Take cover"))
        if ally in page:
            raise RuntimeError("expired alliance still on screen")
        return
    emp = name == "pulse_emp"
    tool = "EMP" if emp else tr("스크램블러", "Scrambler")
    fuse = tr("신관 4s", "Fuse 4s")
    radius = tr("반경 4", "Radius 4")
    use = tr("물품 사용", "Use item")
    page = press(F1, menu=True)
    while not any(row.lstrip().startswith(">") and use in row for row in page.split("\n")):
        page = press(DOWN, menu=True)
    # The grenade is the only thing to use. Enter pulls its pin.
    pin = [tr("핀 뽑기", "Pull pin"), tr("4초 뒤", "Goes off in 4s")]
    press("\r", *pin, menu=tr("Esc 닫기", "Esc close"))
    press("\r", tool, radius, "4.00s")
    press(";")
    press("2", tool, fuse, radius)
    press("@")
    press(
        "7",
        fuse,
        tr("로봇 피해", "Robot damage")
        if emp
        else tr("로봇 일시 우호", "Temporary robot ally"),
    )
    press(".", tool, radius, "3.19s" if emp else "3.17s")
    press(".", tool, radius)
    press(".", tool, radius)
    press(".", tool, radius, "0.19s" if emp else "0.17s")
    save()
    page = press(".")
    if not emp and (ally not in page or "18.17s" not in page):
        raise RuntimeError(f"missing shortened alliance countdown\n{page}")
    if f"^ {tool} " in page:
        raise RuntimeError("spent pulse still has a fuse")
    grenade = tr("EMP 수류탄", "active EMP grenade")
    if emp and ("EMP (53,52)" not in page or grenade not in page):
        raise RuntimeError(f"missing EMP impact report\n{page}")


def turret_fire(press, tr, save, before, *, name):
    """Only an enemy draws the warning. Moving out of a friendly line permits a burst."""
    warning = tr("적이 조준 중! 엄폐하세요", "Enemy aiming! Take cover")
    hostile = name == "turret_hostile"
    if name == "turret_screen":
        for _ in range(3):
            if warning in press("."):
                raise RuntimeError("friendly gun aimed through the survivor")
        save()
        press("8")
    else:
        if (warning in press(".")) != hostile:
            raise RuntimeError(f"{name} displayed the wrong targeting warning")
        save()
    if (warning in press(".")) != hostile:
        raise RuntimeError(f"{name} lost the targeting warning before firing")
    if warning in press("."):
        raise RuntimeError("the targeting warning survived the burst")
    press(
        "?",
        tr("총기", "Gun"),
        "ksub2000_turret_fake",
        "9mmfmj",
        tr("투사체 경로", "Shot path"),
    )
    press("?")


def mounted_fight(press, tr, save, before, *, name):
    """Read the live dodge penalty and inspect the resulting melee roll."""
    panel = press("_")
    penalty = tr("기승 회피 −4", "Mounted dodge −4")
    if (penalty in panel) != (name != "foot_guard"):
        raise RuntimeError(f"{name} displayed the wrong dodge penalty")
    press("\x1b")
    if save() != before:
        raise RuntimeError("reading the mounted penalty consumed an action")
    strike = name == "mount_strike"
    press("l" if strike else ".")
    roll = {"mount_strike": 0, "mount_guard": 20, "foot_guard": 40}[name]
    press("?", tr(f"회피 판정 {roll}", f"Dodge roll {roll}"))
    press("?")


def refused_ride(press, tr, save, before):
    """The horse balks when approaching a hostile, keeping the same saddle."""
    press(
        "_",
        "Willow",
        tr("길들임 · 안장", "Tame · Saddled"),
        "1.40%",
        tr("적 접근 거부", "Will not approach"),
        "6→",
    )
    press("\x1b")
    if save() != before:
        raise RuntimeError("examining the mount spent a turn or a fear roll")
    press("l", tr("적에게 다가가기를 거부", "refuses to approach"), "0.07 s")


def trained_ride(press, tr, save, before):
    """The same direction is available after combat training."""
    panel = press(
        "_", "Willow", tr("전투 훈련 · 안장", "Combat trained · Saddled"), "0.00%"
    )
    if tr("적 접근 거부", "Will not approach") in panel:
        raise RuntimeError("the trained horse still refuses to approach")
    press("\x1b")
    press("l", tr("탑승 중 · 전투 훈련", "Riding · Combat trained"))


def spooked_ride(press, tr, save, before):
    """A fall separates the rider from Willow after five uneventful waits."""
    press("_", "Willow", tr("길들임 · 맨등", "Tame · Bareback"), "5.90%")
    press("\x1b")
    for _ in range(5):
        press(".", tr("기승", "Riding"))
    press(".", tr("놀란 탈것에서 낙마", "Thrown by a spooked mount"), "HP")


def play_with_dog(press, tr, save, before):
    """Cancel without bonding, play for ten seconds, and then finish the game."""
    press("_")
    selected = press(
        "6", "Cedar", tr("Y 놀아주기", "Y Play"), tr("W 먹이 선택", "W Choose food")
    )
    press(
        "y",
        tr("동물과 놀기", "PLAY WITH PET"),
        "5000–12500",
        tr("현재 놀이 의욕 +0", "Current play morale +0"),
    )
    press(F1, tr("최대 10초", "Up to 10 s"), tr("뒤로", "Back"), menu=True)
    press(F1)
    if press("n") != selected:
        raise RuntimeError("declining play changed the selected pet")
    press("\x1b")
    if save() != before:
        raise RuntimeError("the preview started pet play")
    press("_")
    press("6")
    press("y")
    press("x", tr("놀이 중단", "Play paused"), "10.00s")
    press("_")
    press("6", tr("Y 놀이 계속", "Y Resume play"))
    press(
        "y",
        tr("남은 행동력", "Moves left"),
        tr("현재 놀이 의욕 +0", "Current play morale +0"),
    )
    press("Y", tr("놀이 완료", "Play finished"), tr("놀이 의욕 +", "Play morale +"))


def resume_play(press, tr, save, before):
    """Complete an imported activity with forty seconds of work left."""
    press("_")
    press("6", "Cedar", tr("Y 놀이 계속", "Y Resume play"))
    press(
        "y",
        tr("남은 행동력 4000", "Moves left 4000"),
        tr("동물 대기 시간 40s", "Pet wait time 40s"),
        tr("예상 시간 40.00s", "Estimated time 40.00s"),
    )
    press("\r", tr("놀이 완료", "Play finished"), "40.00s")


def choose_meal(press, tr, save, before):
    """Browse a wrong diet and two matching portions, then feed only the last one."""
    press("_")
    selected = press("6", "Cedar", tr("W 먹이 선택", "W Choose food"))
    press(
        "w",
        tr("동물 먹이", "PET FOOD"),
        tr("#2 고양이 사료", "#2 cat food"),
        tr("이 먹이는 거부합니다.", "This food will be refused."),
    )
    press("]", tr("#3 개 사료", "#3 dog food"), tr("남은 분량 1", "Portions 1"))
    press(F1, tr("먹이 건네기", "Offer food"), tr("다음 먹이", "Next food"), menu=True)
    press(F1)
    if press("\x1b") != selected:
        raise RuntimeError("closing the food picker changed the animal selection")
    press("\x1b")
    if save() != before:
        raise RuntimeError("browsing food changed the checkpoint")
    press("_")
    press("6")
    press("w")
    press("[", tr("#4 개 사료", "#4 dog food"), tr("100 행동력", "100 moves"))
    press("\r", tr("동물에게 먹이를 줬습니다.", "Animal fed."))
    press("_")
    press("6")
    press("w", "23:59:59")
    press("]", tr("#3 개 사료", "#3 dog food"), "2/2")
    press("w")
    press("\x1b")


def second_helping(press, tr, save, before):
    """Decline the first offer, then confirm the same meal on a new turn."""
    for answer, left in [("\x1b", "00:30:00"), (".", "00:29:59")]:
        press("_")
        press("6")
        press("w", left)
        press("]", tr("#3 개 사료", "#3 dog food"))
        press(
            ".",
            tr("이미 배가 부릅니다.", "Already well fed."),
            tr("N / Esc 먹이 주지 않기", "N / Esc decline"),
        )
        press(
            F1,
            tr("그래도 먹이 주기", "Feed anyway"),
            tr("먹이 주지 않기", "Decline"),
            menu=True,
        )
        press(F1)
        if answer == ".":
            press(answer, tr("동물에게 먹이를 줬습니다.", "Animal fed."))
        else:
            press(answer, tr("먹이를 주지 않았습니다.", "Feeding declined."))


def wrong_diet(press, tr, save, before):
    """Trying to give a dog cat food takes time but leaves the item in the pack."""
    press("_")
    press("6")
    press(
        "w",
        tr("#2 고양이 사료", "#2 cat food"),
        tr("이 먹이는 거부합니다.", "This food will be refused."),
    )
    press(".", tr("동물이 먹이를 거부했습니다.", "Animal refused the food."))


def fit_armor(press, tr, save, before):
    """Switch suits, cancel once, then fit and remove the second one."""
    leather = tr(
        "소형 네발 동물용 삶은 가죽 장식 마갑", "boiled leather small quadruped"
    )
    press("_")
    selected = press("6", "Cedar", tr("I 보호구", "I Armor"), tr("A 가방", "A Bag"))
    press(
        "i",
        tr("동물 방어구", "PET ARMOR"),
        tr("#2 소형 네발 동물용 케블라 보호대", "#2 Kevlar-lined small quadruped"),
        "772/9000 g",
    )
    press("]", f"#3 {leather}", "+3000 g", tr("200 행동력", "200 moves"))
    press(
        F1,
        tr("방어구 입히기", "Equip armor"),
        tr("다음 방어구", "Next armor"),
        menu=True,
    )
    press(F1)
    if press("\x1b") != selected:
        raise RuntimeError("cancel did not return to the same pet")
    press("\x1b")
    if save() != before:
        raise RuntimeError("choosing a suit spent a turn")
    press("_")
    press("6")
    press("i")
    press("[", leather)
    press("\r", tr("동물에게 방어구를 입혔습니다.", "Pet armor equipped."))
    press("_")
    press("6")
    press(
        "i",
        leather,
        "3772/9000 g",
        tr("타격 +8", "Bash +8"),
        tr("관통 +6", "Stab +6"),
        tr("동물 발밑", "pet's feet"),
    )
    press(
        ".", tr("방어구를 동물 발밑에 놓았습니다.", "Armor placed at the pet's feet.")
    )


def refit_armor(press, tr, save, before):
    """Remove the original equipment and then select it from the animal's tile."""
    press("_")
    press("6")
    press("i", tr("원래 방어구", "Original armor"), tr("방어구 벗기기", "Remove armor"))
    press("\r")
    press("_")
    press("6")
    press(
        "i",
        tr("지면", "Ground"),
        tr(
            "#2 소형 네발 동물용 삶은 가죽 장식 마갑",
            "#2 boiled leather small quadruped",
        ),
    )
    press("\r", tr("동물에게 방어구를 입혔습니다.", "Pet armor equipped."))


def heavy_armor(press, tr, save, before):
    """A suit that would bring the load exactly to 9 kg fails for free."""
    press("_")
    press("6")
    empty = press(
        "i", "6000/9000 g", tr("맞는 방어구가 없습니다.", "No suitable armor.")
    )
    assert_refused(
        press, tr, ".", empty, "an unavailable suit could be confirmed"
    )
    press("i")
    press("\x1b")
    if save() != before:
        raise RuntimeError("a rejected suit changed the checkpoint")


def cross_with_lead(press, tr, save, before, *, up):
    """The lead only crosses after the owner steps clear of the landing."""
    stair = tr("] 위층으로", "] upstairs") if up else tr("[ 아래층으로", "[ downstairs")
    press(
        "m",
        stair,
        tr("이 층 동물 1", "Pets here 1"),
        tr("계단을 벗어나면 따라올 수 있음", "Move away so led pets can follow"),
    )
    press("m")
    action = (
        tr("위층 · 목줄로 동행 가능", "Ascend · led pets may follow")
        if up
        else tr("아래층 · 목줄로 동행 가능", "Descend · led pets may follow")
    )
    if action not in press(F1, menu=True):
        press("\x1b[C", action, menu=True)
    press(F1)
    if save() != before:
        raise RuntimeError("looking at a possible stair crossing changed the pet")
    press("]" if up else "[")
    if tr("이 층 동물", "Pets here") in press("m"):
        raise RuntimeError("the animal moved to the landing with the owner")
    press("m")
    if up:
        for _ in range(4):
            press(".")
    press("h")
    if up:
        for _ in range(4):
            press(".")
    press("h")


def release_before_climbing(press, tr, save, before):
    """Let go without removing the rope, then check the original stair warning."""
    press("_")
    press("6", "Cedar", tr("E 이끌기 중단", "E Stop leading"))
    press("e", tr("동물 이끌기를 중단했습니다.", "Stopped leading your pet."))
    stair_warning(press, tr, up=True, count=1)
    for key in "]hh....":
        press(key)


def finish_pet_stash(press, tr, save, before, *, name):
    """Inspect the queue for free and confirm, cancel, or spill onto the ground."""
    press(
        "_",
        tr("가방 보관 작업", "PET TRANSFER"),
        tr("남은 행동력 331", "Moves left 331"),
        tr("돌 ×1", "rock ×1"),
        tr("9mm 탄약 ×7", "9x19mm JHP ×7"),
        tr("짧은 밧줄 ×1", "short rope ×1"),
    )
    press("\x1b")
    if save() != before:
        raise RuntimeError("closing the pending transfer changed the queue")
    press("_")
    if name == "pet_cancel":
        press("n", tr("가방 보관 작업을 취소했습니다.", "Pet transfer cancelled."))
        return
    spill = name == "pet_spill"
    press(
        "x",
        tr("보관 중", "In progress"),
        tr("바닥 1", "Dropped 1") if spill else tr("가방 1", "Stored 1"),
    )
    press(
        "_",
        tr("남은 행동력 219", "Moves left 219"),
        tr("행동력 잔액 -20", "Move balance -20"),
    )
    press(
        "y",
        tr("보관 완료", "Finished"),
        tr("바닥 2", "Dropped 2") if spill else tr("가방 2", "Stored 2"),
    )


def stash_stacks(press, tr, save, before, *, limited):
    """Confirm a partial stack and verify that skipped cargo costs nothing."""
    for key in "_6":
        press(key)
    press("a", tr("M 여러 물품", "M Multi"))
    press("m", tr("여러 물품 넣기", "STORE MULTIPLE"), tr("붕대", "Bandages"), "0/3")
    press("2", "2/3", tr("102 행동력", "102 moves"))
    press("]")
    if limited:
        press(
            "x",
            tr("제외 1", "Skipped 1"),
            "2806/3000 ml",
            tr("102 행동력", "102 moves"),
        )
    else:
        press("1", "1/50")
        press("2", "12/50")
        press("]")
        press(" ", tr("넣을 묶음 3", "Stacks to store 3"), "366/3000 ml")
    expected = 1 if limited else 3
    skipped = 1 if limited else 0
    press(
        ".",
        tr(f"가방에 넣은 묶음 {expected}", f"Stacks stored {expected}"),
        tr(f"제외 {skipped}", f"Skipped {skipped}"),
    )


def stash_items(press, tr, save, before):
    """Store two objects, take one, put it back and drop both without removing the bag."""

    def bag(*labels):
        press("_")
        press("6", "Cedar", tr("A 가방", "A Bag"))
        return press("a", tr("허리 주머니", "fanny"), *labels)

    empty = bag(tr("S 넣기", "S Store"))
    press("s", tr("#2 돌", "#2 rock"), tr("112 행동력", "112 moves"))
    press("]", tr("#3 짧은 밧줄", "#3 short rope"), tr("118 행동력", "118 moves"))
    if press("\x1b") != empty:
        raise RuntimeError("cancel did not return to the original bag")
    press("a")
    press("\x1b")
    if save() != before:
        raise RuntimeError("browsing the storage selection changed the world")
    bag()
    press("s", tr("#2 돌", "#2 rock"))
    press("\r", tr("동물 가방에 넣었습니다.", "Item stored in the pet bag."))
    bag("250/3000 ml", tr("> #2 돌", "> #2 rock"))
    press("s", tr("#3 짧은 밧줄", "#3 short rope"))
    press(".")
    bag("610/3000 ml", tr("T 꺼내기", "T Take"), tr("D 모두 내려놓기", "D Drop all"))
    press(F1, tr("모두 내려놓기", "Drop all"), menu=True)
    press(F1)
    press("]", tr("> #3 짧은 밧줄", "> #3 short rope"))
    press("t", tr("> #3 짧은 밧줄", "> #3 short rope"), tr("0 행동력", "0 moves"))
    press("\r", tr("동물 가방에서 꺼냈습니다.", "Item taken from the pet bag."))
    bag("250/3000 ml")
    press("s", tr("#3 짧은 밧줄", "#3 short rope"))
    press("\r")
    bag("610/3000 ml")
    press(
        "d",
        tr("내용물만 발밑에 놓습니다.", "Drop the contents and keep the bag fitted."),
        tr("200 행동력", "200 moves"),
    )
    press("\r", tr("내용물을 발밑에 놓았습니다.", "Contents placed at your feet."))


def take_last_slot(press, tr, save, before):
    """Wrap to the last native slot on a second page of identical items."""
    press("_")
    press("6")
    if tr("S 넣기", "S Store") in press("a", "3000/3000 ml", "1/12"):
        raise RuntimeError("a full pet bag offered another deposit")
    press("t", tr("0 행동력", "0 moves"))
    press("[", "12/12", tr("> 돌", "> rock"))
    press("\r")
    press("_")
    press("6")
    press("a", "2750/3000 ml", "1/11", tr("S 넣기", "S Store"))


def fit_pet_bag(press, tr, save, before, *, spare=False):
    """Cancel with the purse highlighted and then use the same item twice."""
    press("_")
    previous = press("6", "Cedar", tr("A 가방", "A Bag"))
    attach = tr("가방 달기", "Attach bag")
    if spare:
        press("a", "1/3", tr("#1 배낭", "#1 backpack"), attach)
        press("]", "2/3", tr("#2 허리 주머니", "#2 fanny"), "3000 ml")
        press("]", "3/3", tr("#3 손가방", "#3 purse"))
    else:
        press("a", "1/2", tr("#2 허리 주머니", "#2 fanny"), "3000 ml", attach)
        press("]", "2/2", tr("#3 손가방", "#3 purse"))
    press(F1, tr("다음", "Next"), tr("가방 달기", "Attach bag"), menu=True)
    press(F1)
    if press("\x1b") != previous:
        raise RuntimeError("closing the bag did not return to the pet")
    press("\x1b")
    if save() != before:
        raise RuntimeError("browsing bags changed the checkpoint")
    press("_")
    press("6")
    press("a")
    press("[", tr("#3 손가방", "#3 purse"), tr("200 행동력", "200 moves"))
    press("\r", tr("가방을 달았습니다.", "Bag attached."))
    press("_")
    press("6", tr("묶임", "Tied"))
    press(
        "a",
        tr("#3   손가방", "#3   purse"),
        tr("비어 있음", "Empty"),
        tr("가방 벗기기", "Remove bag"),
    )
    press(".", tr("가방을 발밑에 놓았습니다.", "Bag placed at your feet."))


def remove_pet_bag(press, tr, save, before):
    """Inspect the second original slot without changing the removal operation."""
    press("_")
    press("6", "Cedar", tr("A 가방", "A Bag"))
    press(
        "a",
        tr("원래 가방", "Original bag"),
        tr("허리 주머니", "fanny"),
        tr("> 돌", "> rock"),
        "/3000 ml",
    )
    press(
        "]",
        tr("> 짧은 밧줄", "> short rope"),
        tr("400 행동력", "400 moves"),
        tr("가방과 내용물을 발밑에 놓습니다.", "The bag and contents go to your feet."),
    )
    press("\r", tr("가방을 발밑에 놓았습니다.", "Bag placed at your feet."))


def push_companion(press, tr, save, before, *, name):
    """The live save key must not push the animal or change the selected direction."""
    direction = "3" if name == "push_drone" else "6"
    press("_")
    press(direction, tr("> 밀치기", "> Push away"), tr("P 저장", "P save"))
    saved = save()
    if json.loads(saved)["game"]["actions"] != json.loads(before)["game"]["actions"]:
        raise RuntimeError("saving an open companion menu committed a push")
    blocked = name in {"push_wall", "push_occupied"}
    feedback = (
        tr("밀었지만 움직이지 않았습니다.", "Pushed, but it stayed in place.")
        if blocked
        else tr("한 칸 밀어냈습니다.", "Pushed one tile away.")
    )
    press(">", feedback)


def individual_orders(press, tr, save, before):
    """Mixed-case shortcuts are a name. Escape must leave the same rope selected."""
    rename = tr("N 이름 바꾸기", "N Rename")
    engage = tr("O 전투 재개", "O Engage enemies")
    ignore = tr("O 전투 중단", "O Ignore enemies")
    press("_")
    if ignore in press("6", "Cedar", rename):
        raise RuntimeError("the pet dog cannot obey an individual combat order")
    selected = press("]", tr("#3 짧은 플라스틱 밧줄", "#3 short plastic rope"))
    press("n", "Cedar", "0/20")
    for ch in "QRP":
        press(ch)
    if press("\x1b") != selected:
        raise RuntimeError("cancel lost the direction, pet name or selected rope")
    press("n")
    if press("\r") != selected:
        raise RuntimeError("an empty name changed the pet")
    press("\x1b")
    if save() != before:
        raise RuntimeError("a cancelled name edit changed the checkpoint")
    press("_")
    press("6")
    press("n")
    for ch in "QR 온별":
        press(ch)
    press("\x7f", "QR 온", "5/20")
    press("빛", "QR 온빛", "7/20")
    press("\r", tr("이름을 바꿨습니다.", "Name changed."))
    press("_")
    press("6", "QR 온빛")
    press(UP, rename)
    press("n")
    for ch in "Willow":
        press(ch)
    press(".")
    press("_")
    press("8", "Willow")
    press("4", "Scout", ignore)
    press(F1, tr("전투 중단", "Ignore enemies"), menu=True)
    press(F1)
    press("o", tr("전투 중단을 명령했습니다.", "Ordered to ignore enemies."))
    press("_")
    press("4", engage)
    press("n")
    for ch in "Quartz":
        press(ch)
    press("\r")
    press("_")
    press("2", "Echo", ignore)
    press("4", "Quartz", engage)


def resume_combat(press, tr, save, before):
    """Cancel a permanent order loaded from a native save without a whistle."""
    press("_")
    press("4", "Scout", tr("O 전투 재개", "O Engage enemies"))
    press("o", tr("전투 재개를 명령했습니다.", "Ordered to engage enemies."))


def leash_round_trip(press, tr, save, before):
    """Pick the second rope, cancel, then complete all six pet actions for free."""
    attach = tr("J 목줄 달기", "J Attach leash")
    cycle = tr("[ ] 줄 선택", "[ ] rope")
    first, second = (
        tr("#2 짧은 밧줄", "#2 short rope"),
        tr("#3 짧은 플라스틱 밧줄", "#3 short plastic rope"),
    )
    press("_")
    press("\x1b[C", "Juniper", first, attach, cycle)
    press(F1, tr("다음 줄", "Next rope"), tr("목줄 달기", "Attach leash"), menu=True)
    press(F1)
    press("]", second)
    if attach in press(DOWN):
        raise RuntimeError("a friendly stray inherited the pet's rope menu")
    press("6", first)
    press("[", second)
    press("\x1b")
    if save() != before:
        raise RuntimeError("browsing two ropes changed the checkpoint")
    press("_")
    press("6", first)
    press("]", second)
    press("J", tr("목줄을 달았습니다.", "Leash attached."))
    press("_")
    press("6", tr("목줄 착용 #3", "Leashed #3"), tr("K 묶기", "K Tie"))
    press("k", tr("동물을 묶었습니다.", "Pet tied."))
    press("_")
    press("6", tr("묶임 #3", "Tied #3"), tr("K 풀기", "K Untie"))
    if tr("목줄 벗기기", "Remove leash") in press(F1, menu=True):
        raise RuntimeError("a tied dog offered to remove its leash")
    press(F1)
    press("j", tr("현재 위치와 자세", "Cannot do that"))
    press("k", tr("동물을 풀어줬습니다.", "Pet untied."))
    press("_")
    press("6", tr("E 이끌기", "E Lead"))
    press("e", tr("동물을 이끕니다.", "Leading your pet."))
    press("_")
    press("6", tr("E 이끌기 중단", "E Stop leading"))
    press("e", tr("동물 이끌기를 중단했습니다.", "Stopped leading your pet."))
    press("_")
    press("6", tr("J 목줄 벗기기", "J Remove leash"))
    press("j", tr("목줄을 벗겼습니다.", "Leash removed."))


def existing_leash(press, tr, save, before):
    """Leading unties the original tether. Reuse that same rope on the same dog."""
    press("_")
    press("7", "Rye", tr("묶임 · 원래 목줄", "Tied · Original leash"))
    press("e", tr("동물을 이끕니다.", "Leading your pet."))
    press("_")
    press("7", tr("이끌어감 · 원래 목줄", "Leading · Original leash"))
    press("e")
    press("_")
    press("7", tr("목줄 착용 · 원래 목줄", "Leashed · Original leash"))
    press("j")
    press("_")
    press("7", tr("#2 짧은 밧줄", "#2 short rope"), tr("J 목줄 달기", "J Attach leash"))
    press("j")
    press("_")
    press("7", tr("목줄 착용 #2", "Leashed #2"))
    press("k")


def no_leash(press, tr, save, before):
    """A piece of string is not a tether. Failed commands must not change the save."""
    press("_")
    press("6", "Juniper", tr("목줄로 쓸 줄이 없습니다.", "No suitable rope."))
    if tr("목줄 달기", "Attach leash") in press(F1, menu=True):
        raise RuntimeError("an unsuitable string appeared in the leash menu")
    press(F1)
    press("j", tr("현재 위치와 자세", "Cannot do that"))
    press("_")
    if save() != before:
        raise RuntimeError("trying to use ordinary string changed the checkpoint")


# A 16-tile road has three saved crossings. Wait at the far house
# until the dog has walked up to the survivor, then retrace the route.
TO_DOG = "d" * 387 + "." * 10
WITH_DOG = "a" * 387


def lead_dog(press, tr, save, before):
    """Return with the same dog without blowing a whistle or moving the keeper."""
    press('"')
    press("a")
    press(".")
    for key in TO_DOG:
        press(key)
    escort = tr("개를 의뢰인에게 데려가기", "Lead the dog back to the giver")
    ready = tr("보고 가능", "Report ready")
    away = press("m", escort)
    if "OMT" in away or ready in away:
        raise RuntimeError(
            "the escort still points at the house or offers a remote report"
        )
    press("m")
    for key in WITH_DOG:
        press(key)
    home = press("m", tr("개와 같은 구역", "Dog in this area"), ready)
    if "OMT" in home or escort in home:
        raise RuntimeError("the escort did not finish at the keeper's home")
    press("m")
    press('"')
    press("m", ready)
    press("c")
    press(".")


# The terminal checks the offer, blocked release and hand-in one key at a
# time. Walk the same paths between them as the import and upgrade checks.
CAT_CASES = runpy.run_path(str(Path(__file__).with_name("import-smoke.py")))["CASES"]
ACCEPT_CAT = '"a.'
RETURN_CAT = '"eh."el."c.'


def cat_route(name):
    """Reuse the guide's chase without silently skipping any interaction."""
    outbound, back, _ = CAT_CASES[name]
    if not back.endswith(RETURN_CAT):
        raise ValueError(f"{name} must try the blocked square before releasing the cat")
    if name == "cats_road":
        if not outbound.startswith(ACCEPT_CAT):
            raise ValueError("Claire must issue the cage before the chase")
        outbound = outbound[len(ACCEPT_CAT) :]
    return outbound, back[: -len(RETURN_CAT)]


CAT_ROAD_OUT, CAT_ROAD_BACK = cat_route("cats_road")
CAT_ASSIGNED_OUT, CAT_ASSIGNED_BACK = cat_route("cats_assigned")
_, FROM_CABIN = cat_route("cats_caged")


def accept_cat(press, tr, save, before):
    """New jobs issue a cage before the first trip to the cabin."""
    press('"')
    press("a", tr("수락 시 닭장 지급", "Receive a cage on acceptance"))
    press(".")
    chase_cat(press, tr, save, CAT_ROAD_OUT, CAT_ROAD_BACK)


def rescue_cat(press, tr, save, before):
    """Chase the fleeing assigned cat, then carry it back and release it."""
    chase_cat(press, tr, save, CAT_ASSIGNED_OUT, CAT_ASSIGNED_BACK)


def chase_cat(press, tr, save, outbound, back):
    """Walk the chase sequence, assert capture, and return by the giver."""
    for key in outbound[:-1]:
        press(key)
    press(outbound[-1], tr("고양이 포획 성공", "Cat captured"), tr("0 이동력", "0 moves"))
    captured = save()
    bring_cat(press, tr, save, captured, back=back)


def bring_cat(press, tr, save, before, *, back=FROM_CABIN):
    """Inspect the same numbered carrier before and after returning the cat."""
    label = tr(
        "닭장에 고양이 있음 · HP 12 · 의뢰 #7", "Cat in cage · HP 12 · Mission #7"
    )
    press(";")
    press("2", "> #2", "4250g", tr("고양이 1마리", "1 cat"), label)
    press("\x1b")
    if save() != before:
        raise RuntimeError("inspecting the occupied cage changed the checkpoint")
    press("m", tr("의뢰인에게 복귀", "Return to the giver"))
    press("m")
    for key in back:
        press(key)
    press("m", tr('" E . 방생', '" E . Release cat'))
    press("m")
    press('"')
    press("e", tr(". 고양이 방생", ". Release cat"))
    # Starting at the cabin shifts the local map origin by one OMT.
    # Claire is always one square west of the returning survivor.
    giver = json.loads(before)["game"]["state"]["world"]["community"]["npcs"][0]
    x, y = giver["position"]["x"], giver["position"]["y"]
    press("\x1b[D", tr("고양이를 놓을 칸", "Release square"), f"({x},{y})")
    press(
        ".",
        tr("방생할 칸이 막혔습니다", "Release square blocked"),
        tr("닭장 #2", "Cage #2"),
    )
    press('"')
    press("e")
    press("\x1b[C", f"({x + 2},{y})")
    press(".", tr("고양이 방생 완료", "Cat released"), tr("0 이동력", "0 moves"))
    press(";")
    empty = press("2", "> #2", "  250g  2500ml")
    if label in empty or tr("고양이 1마리", "1 cat") in empty:
        raise RuntimeError("the cat still appears in the released cage")
    press("\x1b")
    press('"')
    press("m", tr("고양이와 같은 구역", "Cat in this area"))
    press("c")
    press(".")


def play(fd, slot, lang, cols, rows, scenario):
    """Use the same frame reader and save controls for every scenario."""

    def tr(ko, en):
        return ko if lang == "ko" else en

    def press(key, *labels, menu=False):
        footer = (
            tr(
                "목록을 보는 동안 게임 시간은 멈춥니다.",
                "Game time is paused while browsing.",
            )
            if menu is True
            else menu or tr("Q 종료", "Q quit")
        )
        screen = frame(fd, key, footer, cols, rows)
        for label in labels:
            if label not in screen:
                raise RuntimeError(f"missing {label!r} after {key!r}\n{screen}")
        return screen

    def save():
        press("p", tr("저장했습니다.", "Game saved."))
        return slot.read_bytes()

    press("", "RUSTY TWILIGHT", tr("F1 행동", "F1 Menu"))
    before = save()
    scenario(press, tr, save, before)
    after = save()
    os.write(fd, b"q")
    return before, after


class Children:
    """Track the live CRT processes of every case so an interrupt stops them all.

    Each case starts its children in its own session, so Ctrl-C reaches only
    this script. After stop(), every live child is killed and no case can start
    another one.
    """

    def __init__(self):
        self.lock = threading.Lock()
        self.live = set()
        self.stopped = False

    def add(self, process):
        with self.lock:
            if not self.stopped:
                self.live.add(process)
                return
        process.kill()
        raise RuntimeError("stopped by an interrupt")

    def discard(self, process):
        with self.lock:
            self.live.discard(process)

    def stop(self):
        with self.lock:
            self.stopped = True
            live = list(self.live)
        for process in live:
            process.kill()


def run(children, command, directory, timeout):
    """Run like subprocess.run(capture_output=True), but let children kill it."""
    with subprocess.Popen(
        command, cwd=directory, stdout=subprocess.PIPE, stderr=subprocess.PIPE
    ) as process:
        children.add(process)
        try:
            stdout, stderr = process.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            process.communicate()
            raise
        finally:
            children.discard(process)
    return subprocess.CompletedProcess(command, process.returncode, stdout, stderr)


def terminal(command, directory, lang, cols, rows, scenario, log, children):
    """Set the PTY size before startup and reap the child on every error path."""
    log(f"Checking {lang} {cols}x{rows} {directory.name}")
    slot = directory / f"{lang}-{cols}.crt"
    # The first start asks whether the player wants the tutorial.
    (directory / ".crt-tutorial-offered").touch()
    env = dict(os.environ, TERM="xterm-256color", XDG_DATA_HOME=str(directory))
    if cols == 56:
        env["NO_COLOR"] = "1"
    else:
        env.pop("NO_COLOR", None)
    master, slave = os.openpty()
    try:
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        with subprocess.Popen(
            [*command, "--lang", lang, "--save", slot],
            cwd=directory,
            env=env,
            stdin=slave,
            stdout=slave,
            stderr=slave,
            start_new_session=True,
        ) as process:
            os.close(slave)
            slave = None
            children.add(process)
            try:
                before, after = play(master, slot, lang, cols, rows, scenario)
                if process.wait(timeout=10):
                    raise RuntimeError(f"terminal exited with {process.returncode}")
            finally:
                children.discard(process)
                if process.poll() is None:
                    process.kill()
    finally:
        os.close(master)
        if slave is not None:
            os.close(slave)
    if slot.read_bytes() != after:
        raise RuntimeError("quitting changed the checkpoint")
    return before, after


def check_case(base, directory, seed, keys, scenario, log, children):
    """Compare each live save with replay, then resume without the BN files."""
    folder = directory / "world"
    start = [*base, "--import-bn-world", folder / "test.sav", "--seed", seed]
    direct = directory / "direct.crt"
    replay = run(
        children, [*start, "--replay", keys, "--save", direct], directory, 120
    )
    if replay.returncode:
        raise RuntimeError(replay.stderr.decode(errors="replace"))
    report = json.loads(replay.stdout)
    expected = direct.read_bytes()
    first = directory / "first.crt"
    for cols, rows in [(56, 21), (80, 24)]:
        for lang in ["ko", "en"]:
            before, after = terminal(
                start, directory, lang, cols, rows, scenario, log, children
            )
            if not first.exists():
                first.write_bytes(before)
                folder.rename(directory / "offline")
                start = [*base, "--load", first]
            if before != first.read_bytes() or after != expected:
                raise RuntimeError(
                    "terminal saves differ from the original or the CLI replay"
                )
    return report, expected


def run_case(base, case, log, children):
    """Play one prepared world, then run its own checks on the replay report."""
    directory, seed, keys, scenario, verify = case
    report, expected = check_case(
        base, directory, seed, keys, scenario, log, children
    )
    if verify is not None:
        verify(report, expected)


def run_cases(base, cases, jobs):
    """Run cases on threads and print their lines in case order.

    Each case uses only its own directory. With one job, lines print at once;
    otherwise each case's lines print when it and all earlier cases are done.
    A failure cancels the cases that have not started, and every failure is
    reported. Return the names of the failed and the cancelled cases.

    An interrupt (Ctrl-C) cancels the cases that have not started, kills the
    running CRT processes, prints the lines already captured and re-raises.
    """
    children = Children()
    runs = []

    def show(lines):
        while lines:
            print(lines.pop(0), flush=True)

    with ThreadPoolExecutor(max_workers=jobs) as pool:
        try:
            for case in cases:
                lines = []
                log = partial(print, flush=True) if jobs == 1 else lines.append
                future = pool.submit(run_case, base, case, log, children)
                runs.append((case[0].name, lines, future))

            def stop(future):
                if not future.cancelled() and future.exception() is not None:
                    for _, _, other in runs:
                        other.cancel()

            for _, _, future in runs:
                future.add_done_callback(stop)
            failed, skipped = [], []
            for name, lines, future in runs:
                wait([future])
                if future.cancelled():
                    skipped.append(name)
                    continue
                show(lines)
                error = future.exception()
                if error is not None:
                    failed.append(name)
                    message = "".join(traceback.format_exception(error))
                    print(f"{name} failed:\n{message}", file=sys.stderr, flush=True)
        except BaseException:
            for _, _, future in runs:
                future.cancel()
            children.stop()
            wait([future for _, _, future in runs])
            for _, lines, _ in runs:
                show(lines)
            raise
    return failed, skipped


def check(binary, data, directory, jobs):
    """Prepare every world in the original order, then play them concurrently.

    Several generators write many worlds into one shared folder, and some write
    into a folder that an earlier generator used. Generating and moving every
    world before any case starts keeps those folders exactly as the serial run
    had them. After that, each case reads and writes only its own directory.
    """
    demo = runpy.run_path(str(Path(__file__).with_name("demo-worlds.py")))
    base = [binary, "--data-dir", data]
    cases = []

    def add(case, seed, keys, scenario, verify=None):
        cases.append((case, seed, keys, scenario, verify))

    truck(demo, directory / "truck" / "world")

    def verify(report, expected):
        if report["training"]["morale"] != 0 or report["elapsed_moves"] != 250:
            raise RuntimeError("unexpected morale or time after the first dose")
        mask = next(item for item in report["item_instances"] if item["instance"] == 4)
        if not (
            mask["id"] == "mask_gas"
            and mask["gas_mask"] == {"active": True, "absorbed": 0}
            and mask["tool_charges"] == 5
            and not mask["equipped"]
        ):
            raise RuntimeError("preparing the mask should leave it charged in the pack")
        if json.loads(expected)["game"]["state"]["world"]["bionics"]["power"] != 1:
            raise RuntimeError("the first dose should leave one joule")

    add(directory / "truck", "42", ";3!;4a", drive_truck, verify)
    demo["unfinished_hunt"](directory / "hunt" / "world")

    def verify(report, _):
        if not (
            report["elapsed_moves"] == 100
            and report["community"]["dialogue"]["topic"] == "success_lie"
            and report["community"]["quest"]["kills"] == 99
            and report["npcs"][0]["credit"] == 97
        ):
            raise RuntimeError(
                "the exposed claim changed the kill count, reward or time"
            )

    add(directory / "hunt", "3", '"!."l', report_hunt, verify)
    demo["tracker"](directory / "tracker" / "world")

    def verify(report, _):
        slot = report["community"]
        if not (
            report["elapsed_moves"] == 200
            and slot["quest"]["native_uid"] == 3
            and slot["native_objective"] == "ready"
            and "tracker_target" not in slot
            and report["npcs"][1]["duty"] == "follow"
        ):
            raise RuntimeError("the badge assignment did not recruit the tracker")

    add(directory / "tracker", "42", '"a."]a."m', recruit_tracker, verify)
    marked_animals(demo, directory / "animals" / "world")

    def verify(report, _):
        slot = report["community"]
        if not (
            slot["quest"]["native_uid"] == 8
            and slot["native_objective"] == "ready"
            and "animal_target" not in slot
            and "horde_target" not in slot
        ):
            raise RuntimeError("the wrong mission received the wolf kill")
        docile = [m["id"] for m in report["monsters"] if m.get("docile")]
        if docile != ["mon_dog"] or report["inventory"]["dog_whistle_wood"] != 1:
            raise RuntimeError(
                "the wooden whistle changed the wrong animal or was consumed"
            )

    add(directory / "animals", "0", ';2ad"n', hunt_wolf, verify)
    demo["road_job"](
        directory / "dog" / "world",
        "RESCUE_DOG",
        "Keeper",
        [["field", 18116], ["house_01_north", 1], ["field", 14283]],
        cities=[dict(x=113, y=100, size=3, name="Garden")],
    )

    def verify(report, _):
        slot = report["community"]
        if not (
            slot["city_target"] == slot["animal_target"] == [116, 100, 0]
            and slot["native_objective"] == "animal"
            and report["inventory"]["dog_whistle"] == 1
            and report["elapsed_moves"] == 100
        ):
            raise RuntimeError(
                "the lost dog offer did not issue one whistle and a house"
            )

    add(directory / "dog", "42", '"a.;2a"m', accept_dog, verify)
    escort = directory / "escort"
    demo["city_jobs"](escort)
    (escort / "city_dog").rename(escort / "world")
    keys = '"a.' + TO_DOG + WITH_DOG + '"c.'

    def verify(report, _):
        if not (
            report["community_report"]["completed"] == "MISSION_RESCUE_DOG"
            and report["inventory"]["dog_whistle"] == 1
            and [m["id"] for m in report["monsters"]] == ["mon_dog"]
        ):
            raise RuntimeError("the dog did not return with the survivor")

    add(escort, "42", keys, lead_dog, verify)

    def take(folder, name):
        """Move one generated world out of a shared folder into its case."""
        case = directory / name
        case.mkdir()
        (folder / name).rename(case / "world")
        return case

    stairs = directory / "stairs"
    demo["animal_jobs"](stairs)
    demo["stair_dogs"](stairs)
    for name, keys, scenario, moves, count in [
        ("dog_stairs", '];2a....["u.', whistle_upstairs, 700, 2),
        ("dog_landing", "];2a[]", clear_landing, 300, 1),
    ]:

        def verify(report, _, name=name, moves=moves, count=count):
            dogs = report["monsters"]
            if not (
                report["elapsed_moves"] == moves
                and report["stairs"]["animals_staying"] == len(dogs) == count
                and all(d["docile"] and d["following"] for d in dogs)
                and report["inventory"]["dog_whistle"] == 1
            ):
                raise RuntimeError(f"{name} changed the whistle, dogs or stair cost")

        add(take(stairs, name), "42", keys, scenario, verify)
    leashes = directory / "leashes"
    demo["leash_dogs"](leashes)
    for name, keys, scenario in [
        ("dog_leash", "_6]j_6k_6k_6e_6e_6j", leash_round_trip),
        ("dog_tied", "_7e_7e_7j_7j_7k", existing_leash),
        ("dog_no_rope", "", no_leash),
    ]:

        def verify(report, _, name=name):
            state = report["monsters"][0]["leash"]
            if not (
                report["elapsed_moves"] == 0
                and state["leashed"] == state["tied"] == (name == "dog_tied")
                and not state["leading"]
            ):
                raise RuntimeError(f"{name} changed time or the pet's final order")

        add(take(leashes, name), "42", keys, scenario, verify)
    orders = directory / "orders"
    demo["pet_pushes"](orders)
    for name in ["push_dog", "push_wall", "push_occupied", "push_tied", "push_drone"]:
        keys = "_3>" if name == "push_drone" else "_6>"

        def verify(report, _, name=name):
            if report["elapsed_moves"] != 30:
                raise RuntimeError(f"{name} did not spend 30 moves")

        add(
            take(orders, name),
            "42",
            keys,
            partial(push_companion, name=name),
            verify,
        )
    demo["pet_orders"](orders)
    for name, keys, scenario in [
        ("pet_orders", "_6nQR 온빛._8nWillow._4o_4nQuartz._4", individual_orders),
        ("pet_docile", "_4o", resume_combat),
    ]:

        def verify(report, _, name=name):
            quiet = [m["name"] for m in report["monsters"] if m.get("docile")]
            if report["elapsed_moves"] != 0 or quiet != (
                ["Quartz"] if name == "pet_orders" else []
            ):
                raise RuntimeError(f"{name} changed time or the wrong drone")

        add(take(orders, name), "42", keys, scenario, verify)
    bags = directory / "bags"
    demo["pet_bags"](bags)
    for name, keys, scenario, items in [
        ("pet_bag", "_6a[._6a.", fit_pet_bag, ["purse"]),
        ("pet_bag_room", "_6a[._6a.", partial(fit_pet_bag, spare=True), ["purse"]),
        ("pet_packed", "_6a].", remove_pet_bag, ["fanny", "rock", "rope_6"]),
    ]:

        def verify(report, _, name=name, items=items):
            ground = sorted(
                i["id"]
                for i in report["item_instances"]
                if i["position"] == report["player"]
            )
            pet = report["monsters"][0]
            if not (
                report["elapsed_moves"] == 400
                and ground == items
                and pet["leash"]["tied"]
                and not pet["bag"]["equipped"]
            ):
                raise RuntimeError(
                    f"{name} changed the dropped items, leash or removal time"
                )

        add(take(bags, name), "42", keys, scenario, verify)
    storage = directory / "storage"
    demo["pet_storage"](storage)
    for name, keys, scenario, moves, count in [
        ("pet_stash", "_6as._6as._6at]._6as._6ad.", stash_items, 548, 0),
        ("pet_full", "_6at[._6a", take_last_slot, 0, 11),
    ]:

        def verify(report, _, name=name, moves=moves, count=count):
            pet = report["monsters"][0]
            if not (
                report["elapsed_moves"] == moves
                and len(pet["bag"]["contents"]) == count
                and pet["leash"]["tied"]
                and pet["bag"]["native_bag"]
            ):
                raise RuntimeError(f"{name} changed a slot, time, or pet equipment")

        add(take(storage, name), "42", keys, scenario, verify)
    demo["pet_stash_activities"](storage)
    for name, keys in [
        ("pet_pending", "_x_."),
        ("pet_cancel", "_n"),
        ("pet_spill", "_x_y"),
    ]:

        def verify(report, _, name=name):
            if "pet_stash_activity" in report["movement"]:
                raise RuntimeError(f"{name} left an active transfer")

        add(
            take(storage, name),
            "42",
            keys,
            partial(finish_pet_stash, name=name),
            verify,
        )
    demo["pet_stacks"](storage)
    for name, keys, moves in [
        ("pet_multi", "_6am2]12]x.", 317),
        ("pet_limited", "_6am2]x.", 102),
    ]:

        def verify(report, _, name=name, moves=moves):
            if report["elapsed_moves"] != moves:
                raise RuntimeError(f"{name} paid for the wrong items")

        add(
            take(storage, name),
            "42",
            keys,
            partial(stash_stacks, limited=name == "pet_limited"),
            verify,
        )
    leads = directory / "leads"
    demo["led_stairs"](leads)
    for name, keys, moves in [
        ("led_up", "]....h....h", 1100),
        ("led_down", "[hh", 300),
        ("led_loose", "_6e]hh....", 700),
    ]:
        if name == "led_loose":
            scenario = release_before_climbing
        else:

            def scenario(press, tr, save, before, up=name == "led_up"):
                cross_with_lead(press, tr, save, before, up=up)

        def verify(report, _, name=name, moves=moves):
            dogs = report["monsters"]
            if report["elapsed_moves"] != moves or [m["name"] for m in dogs] != (
                [] if name == "led_loose" else ["Cedar"]
            ):
                raise RuntimeError(
                    f"{name} changed the time or number of dogs on the new floor"
                )

        add(take(leads, name), "42", keys, scenario, verify)
    armor = directory / "armor"
    demo["pet_armor"](armor)
    for name, keys, scenario, moves in [
        ("pet_armor", "_6i]._6i.", fit_armor, 400),
        ("pet_armored", "_6i._6i.", refit_armor, 400),
        ("pet_burdened", "", heavy_armor, 0),
    ]:

        def verify(report, _, name=name, moves=moves):
            pet = report["monsters"][0]
            if not (
                report["elapsed_moves"] == moves
                and pet["leash"]["tied"]
                and pet["pet_armor"]["equipped"] == (name == "pet_armored")
            ):
                raise RuntimeError(f"{name} changed the time, leash or armor slot")

        add(take(armor, name), "42", keys, scenario, verify)
    meals = directory / "meals"
    demo["pet_meals"](meals)
    for name, keys, scenario, moves in [
        ("pet_meal", "_6w[.", choose_meal, 100),
        ("pet_fed", "_6w].n_6w]..", second_helping, 200),
        ("pet_diet", "_6w.", wrong_diet, 100),
    ]:

        def verify(report, _, name=name, moves=moves):
            if not (
                report["elapsed_moves"] == moves
                and report["inventory"]["catfood"] == 1
                and report["inventory"].get("dogfood", 0) == int(name != "pet_diet")
            ):
                raise RuntimeError(f"{name} consumed the wrong food or time")

        add(take(meals, name), "42", keys, scenario, verify)
    games = directory / "games"
    demo["pet_games"](games)
    for name, keys, scenario in [
        ("pet_play", "_6yx_6y.", play_with_dog),
        ("pet_playing", "_6y.", resume_play),
        ("pet_paused", "_6y.", resume_play),
    ]:

        def verify(report, _, name=name):
            elapsed = report["elapsed_moves"]
            if not (
                3 <= report["training"]["pet_play_morale"] <= 10
                and (
                    5000 <= elapsed <= 12500 if name == "pet_play" else elapsed == 4000
                )
            ):
                raise RuntimeError(f"{name} changed play duration or morale")

        add(take(games, name), "42", keys, scenario, verify)
    lessons = directory / "lessons"
    demo["pet_lessons"](lessons)
    for name, keys, scenario in [
        ("pet_train", "_6+x_6+", train_dog),
        ("pet_lesson", "_6+._6+", finish_training),
        ("pet_bonded", "_6+._6+", finish_bonded_training),
    ]:

        def verify(report, _, name=name):
            preview = report["mobility"]["training_preview"]
            if not (
                report["elapsed_moves"] == (1000 if name == "pet_train" else 100)
                and preview["level"]
                == {"pet_train": 0, "pet_lesson": 1, "pet_bonded": 3}[name]
                and report["monsters"][0]["hp"] == 30
            ):
                raise RuntimeError(
                    f"{name} changed the elapsed time, training level or health"
                )

        add(take(lessons, name), "42", keys, scenario, verify)
    rides = directory / "rides"
    demo["companions"](rides)
    for name, keys in [
        ("milk", "_6,]x_."),
        ("milk_drink", "_6,x_e"),
        ("milk_pour", "_6,g2]]."),
        ("milk_spill", "_6,._g5."),
        ("shear", "_x_."),
        ("mech_charge", "__._"),
        ("mech_wall", "llll?"),
        ("mech_collision", "llll?"),
        ("horse_sap", ".?"),
        ("horse_bile", ".?"),
        ("mech", "_6-._6ml_4d_6-."),
        ("mech_burst", "_6-._6m*m6."),
        ("mech_card", "_6-._6-._6m"),
        ("bot_card", "_2-._6-."),
        ("grocery_pay", "_6-15."),
        ("grocery_expire", "." * 31),
        ("bot_off", "_6-._2-."),
        ("bot_deploy", "_6-.,a6"),
        ("bot_hauler", "_6-.,a2"),
        ("bot_drone", ";2a"),
        ("bot_reload", "_6-]._6-]._6-[."),
        ("horse_melee", "..?"),
        ("horse_acid", "..?"),
    ]:
        # The seed sets the rolls of a fight: these blows must fling the hulk.
        seed = "0" if name in ("mech_wall", "mech_collision") else "42"
        add(take(rides, name), seed, keys, partial(companion_actions, name=name))
    demo["death_effects"](rides)
    for name in ("wreck_magazines", "acid_remains", "smoke_burst"):
        keys = "@t1.dd,4.,5.,6." if name == "wreck_magazines" else "dd"
        seed = "0" if name == "wreck_magazines" else "317"
        add(take(rides, name), seed, keys, partial(death_effects, name=name))
    demo["death_spawns"](rides)
    for name, keys in [
        ("split_worm", "dd"),
        ("split_blob", "@t1.ddd"),
        ("split_truce", "/d.........."),
        ("roach_nest", "dd"),
    ]:
        seed = "0" if name == "split_truce" else "317"
        add(take(rides, name), seed, keys, partial(death_spawns, name=name))
    demo["death_bursts"](rides)
    for name, keys in [
        ("blast_chain", "d."),
        ("blast_wall", "ddw"),
        ("fuel_spark", "d."),
        ("fuel_fire", "d."),
        ("burning_zombie", "....."),
    ]:
        seed = "0" if name in ("blast_wall", "blast_chain") else "317"
        add(take(rides, name), seed, keys, partial(death_bursts, name=name))
    demo["pulses"](rides)
    for name in ("pulse_emp", "pulse_scramble", "pulse_expiry"):
        keys = ".." if name == "pulse_expiry" else "{use-item:128:.};2@7....."
        seed = "2" if name == "pulse_emp" else "317"
        add(take(rides, name), seed, keys, partial(robot_pulses, name=name))
    demo["turrets"](rides)
    for name in ("turret_friend", "turret_hostile", "turret_screen"):
        keys = "...8.." if name == "turret_screen" else "..."
        add(take(rides, name), "317", keys, partial(turret_fire, name=name))
    demo["mounted_combat"](rides)
    for name in ["mount_strike", "mount_guard", "foot_guard"]:
        add(
            take(rides, name),
            "42",
            "l" if name == "mount_strike" else ".",
            partial(mounted_fight, name=name),
        )
    demo["mounted_threats"](rides)
    for name, seed, keys, scenario in [
        ("mount_refusal", "42", "l", refused_ride),
        ("mount_trained", "42", "l", trained_ride),
        # The seed sets the rolls of the fear: five waits pass before the fall.
        ("mount_spooked", "0", "......", spooked_ride),
    ]:

        def verify(report, _, name=name):
            movement = report["movement"]
            if not (
                movement["mount_refusal"] == (name == "mount_refusal")
                and ("mount_fall" in movement) == (name == "mount_spooked")
                and report["monsters"][0]["ridden"] == (name != "mount_spooked")
            ):
                raise RuntimeError(f"{name} lost the last riding action")

        add(take(rides, name), seed, keys, scenario, verify)
    demo["mounted_floors"](rides)

    def verify(report, _):
        if (
            report["elapsed_moves"] != 14
            or report["bn_import"]["current_position"][2] != 1
        ):
            raise RuntimeError("the aligned crossing did not reach the upper floor")

    add(take(rides, "mount_aligned"), "42", "]", bypass_upstairs, verify)

    def verify(report, _):
        if (
            report["elapsed_moves"] != 14
            or report["bn_import"]["current_position"][2] != 1
        ):
            raise RuntimeError("the confirmed crossing did not reach the upper floor")

    add(take(rides, "mount_push"), "42", "]y", push_upstairs, verify)
    for name, keys, scenario in [
        ("mount_stairs", "][", ride_upstairs),
        ("mount_ladder", "][", ride_upstairs),
        ("mount_horse_block", "", partial(blocked_ride, ladder=False)),
        ("mount_dog_block", "", partial(blocked_ride, ladder=True)),
    ]:

        def verify(report, _, name=name):
            if report["elapsed_moves"] or not report["monsters"][0]["ridden"]:
                raise RuntimeError(f"{name} spent time or lost the rider")

        add(take(rides, name), "42", keys, scenario, verify)
    demo["airborne"](directory / "airborne" / "world")

    def verify(report, _):
        (craft,) = report["vehicles"]
        if (
            report["bn_import"]["current_position"][2] != 0
            or craft["speed"] != 0
            or not craft["engine_on"]
        ):
            raise RuntimeError("the helicopter did not land with a running engine")

    add(directory / "airborne", "42", "5][[[", fly_helicopter, verify)

    demo["double_decker"](directory / "decks" / "world")

    def verify(report, _):
        if not (
            report["bn_import"]["current_position"] == [-6, -6, 0]
            and [len(v["parts"]) for v in report["vehicles"]] == [16, 16]
            and report["elapsed_moves"] == 200
        ):
            raise RuntimeError("the vehicle stairs changed the bus or their cost")

    add(directory / "decks", "42", "][", change_decks, verify)
    roads = directory / "roads"
    demo["pack_jobs"](roads)
    for folder, seed, scenario, outbound, back, elapsed in [
        ("cats_road", "42", accept_cat, ACCEPT_CAT + CAT_ROAD_OUT, CAT_ROAD_BACK, 63125),
        ("cats_assigned", "0", rescue_cat, CAT_ASSIGNED_OUT, CAT_ASSIGNED_BACK, 57500),
        ("cats_caged", "42", bring_cat, "", FROM_CABIN, 28400),
    ]:
        keys = outbound + back + RETURN_CAT

        def verify(report, _, folder=folder, elapsed=elapsed):
            if not (
                report["community_report"]["completed"] == "MISSION_ISHERWOOD_CLAIRE_3"
                and report["inventory"]["isherwood_herbal_remedies"] == 1
                and report["inventory"]["chicken_cage"] == 1
                and report["elapsed_moves"] == elapsed
            ):
                raise RuntimeError(f"{folder} changed its turn cost, cage, or reward")

        # The cat flees by the rolls of a fight, so the way out fits one seed.
        add(take(roads, folder), seed, keys, scenario, verify)
    failed, skipped = run_cases(base, cases, jobs)
    if failed:
        message = f"{len(failed)} of {len(cases)} cases failed: {', '.join(failed)}"
        if skipped:
            message += f"; {len(skipped)} did not start: {', '.join(skipped)}"
        sys.exit(message)
    print(
        "Both languages and sizes matched CLI replay for vehicles, supplies and missions."
    )


def default_jobs():
    """Use one thread per usable core, at most 16; each case runs one CRT process."""
    return min(len(os.sched_getaffinity(0)) or 1, 16)


def positive(text):
    jobs = int(text)
    if jobs < 1:
        raise argparse.ArgumentTypeError("--jobs must be at least 1")
    return jobs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "binary", nargs="?", type=Path, default=Path("target/release/crt")
    )
    parser.add_argument("data", nargs="?", type=Path, default=Path("data/json"))
    parser.add_argument(
        "-j",
        "--jobs",
        type=positive,
        default=default_jobs(),
        help="cases to run at once (default: %(default)s)",
    )
    args = parser.parse_args()
    with TemporaryDirectory() as tmp:
        check(
            args.binary.resolve(strict=True),
            args.data.resolve(strict=True),
            Path(tmp),
            args.jobs,
        )


if __name__ == "__main__":
    main()
