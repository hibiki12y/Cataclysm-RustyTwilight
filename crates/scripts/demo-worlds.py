#!/usr/bin/env python3
"""Create small, synthetic BN v30 inputs for the CRT README examples.

Run from the checkout with a new output path, for example
    python3 crates/scripts/demo-worlds.py demo
    cargo run --locked -- --import-bn demo/player.sav --character-info
    cargo run --locked -- --import-bn-world demo/trap/test.sav --seed 8 --replay '|6y.'
The examples use ordinary map files and require no SQLite database or BN installation.
Keep CRT checkpoints outside the generated worlds.
"""

import argparse
import json
from pathlib import Path


CHARACTER = "#Q1JUIEV4cGxvcmVy.sav"  # BN's encoded filename for CRT Explorer


def write(path, data):
    """Only write new files. BN version headers belong to saves and overmaps."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("x", encoding="utf-8") as output:
        if path.suffix != ".map":
            output.write("# version 30\n")
        json.dump(data, output, ensure_ascii=False)
        output.write("\n")


def character(
    path, position=(2400, 2400, 0), monsters=(), turn=0, *, kills=None, **traits
):
    player = dict(
        id=1,
        name="CRT Explorer",
        abs_pos=position,
        str_max=8,
        dex_max=8,
        int_max=8,
        per_max=8,
        stamina=8000,
    )
    player.update(traits)
    save = dict(turn=turn, player=player, active_monsters=monsters)
    if kills is not None:
        save["kill_tracker"] = dict(kills=kills)
    write(path, save)


def map_tile(world, tile_x, tile_y, z, chunks):
    """BN stores the submaps of a 24×24 overmap tile in a single file."""
    folder = world / "maps" / f"{tile_x // 32}.{tile_y // 32}.{z}"
    write(folder / f"{tile_x}.{tile_y}.{z}.map", chunks)


def submap(world, x=200, y=200, z=0, terrain=(("t_floor", 144),), **features):
    chunk = dict(version=30, coordinates=[x, y, z], terrain=terrain, **features)
    map_tile(world, x // 2, y // 2, z, [chunk])


def overmap(world, **features):
    write(world / "o.0.0", dict(layers=[[["field", 180 * 180]]] * 21, **features))


def item(name, content=None, **properties):
    if content is not None:
        properties["contents"] = {"items": [content]}
    return dict(typeid=name, **properties)


def midnight_puppies(world):
    """One pet and one friendly puppy share the same inherited growth deadline."""
    pups = []
    for x, pet in [(2401, False), (2402, True)]:
        effects = {
            "well_fed": {
                "12": dict(eff_type="well_fed", bp="num_bp", duration=1234, intensity=1)
            }
        }
        if pet:
            effects["pet"] = {
                "12": dict(eff_type="pet", bp="num_bp", duration=1, intensity=1)
            }
        pups.append(
            dict(
                typeid="mon_dog_pup",
                pos_abs=[x, 2401, 0],
                hp=3,
                friendly=-1,
                upgrades=True,
                upgrade_time=153,
                effects=effects,
            )
        )
    character(world / "test.sav", monsters=pups, turn=137 * 86400 - 1)
    submap(world)
    overmap(world)
    write(world / "master.gsav", dict(evolution_day_offset=365, active_missions=[]))
    # World options have no save header, including for SQLite worlds.
    with (world / "worldoptions.json").open("x", encoding="utf-8") as output:
        json.dump([dict(name="ANIMAL_LIFE_CYCLE_SCALING", value="125%")], output)


def survivors(root):
    for name in ["player.sav", "glock_19.sav"]:
        character(
            root / name,
            weapon=item("glock_19", item("glockmag", item("9mm", charges=7))),
            martial_arts_data=dict(
                ma_styles=["style_boxing"], style_selected="style_boxing"
            ),
        )
    character(
        root / "powers.sav",
        traits=["QUICK"],
        mutations={"QUICK": {}, "NIGHTVISION": {}},
        my_bionics=[
            dict(id="bio_power_storage"),
            dict(id="bio_power_storage"),
            dict(id="bio_batteries"),
            dict(id="bio_flashlight", powered=True, charge=1),
        ],
        power_level="12 kJ",
        max_power_level="200 kJ",
        learned_recipes=["cattail_jelly"],
        magic=dict(mana=613, spellbook=[dict(id="magic_missile", xp=5332)]),
    )

    # Bring supplies for all five deliveries. The rooftop job needs
    # a separate promise after Dave has received the large boxes.
    character(
        root / "dave.sav",
        turn=43200,
        str_max=20,
        dex_max=20,
        skills={"melee": {"level": 10}},
        inv=[item("box_small") for _ in range(40)]
        + [item("duct_tape", charges=200)]
        + [item("box_medium") for _ in range(10)]
        + [item("plastic_sheet") for _ in range(10)]
        + [item("box_large") for _ in range(5)],
    )

    # The 1,000 requested lumps arrive loose. Step off the starting
    # square and back to collect the overflow before heading to the gate.
    # They weigh 530 kg, and nobody lifts more than four times the capacity
    # of 13 kg and 4 kg for each point of strength.
    character(
        root / "rider.sav",
        turn=43200,
        name="Rider",
        str_max=32,
        dex_max=14,
        per_max=10,
        stamina=10000,
        skills={"survival": 4, "melee": 10, "bashing": 10, "dodge": 10},
        worn=[item("backpack"), item("jacket_leather")],
        weapon=item("bat_metal_bolted"),
        inv=[item("horse_tack")] + [item("clay_lump") for _ in range(1000)],
    )
    character(
        root / "tailor.sav",
        turn=90062,
        skills={"tailor": {"level": 6}},
        mutations={"SMALL2": {}},
        worn=[item("hoodie")],
    )


def residents(world):
    """One immobilized follower and one immune guard across a negative map coordinate."""
    character(world / "test.sav", (-20, 60, 1), turn=90062)
    common = dict(
        my_fac="no_faction",
        myclass="NC_SCAVENGER",
        str_max=8,
        chatbin={"first_topic": "TALK_NPC_EVAC_SURVIVOR"},
        inv=[],
        body={"torso": {"hp_cur": 83, "hp_max": 87}},
    )
    follower = dict(
        common,
        id=2,
        name="Neighbor",
        abs_pos=[-23, 60, 1],
        attitude=3,
        effects={
            "webbed": {"12": dict(bp=12, eff_type="webbed", duration=1, intensity=3)}
        },
    )
    guard = dict(
        common,
        id=3,
        name="Walker",
        abs_pos=[-22, 62, 1],
        attitude=1,
        mutations={"WEB_WALKER": {}},
    )
    write(
        world / "o.-1.0",
        dict(layers=[[["field", 180 * 180]]] * 21, npcs=[follower, guard]),
    )
    submap(world, -2, 5, 1, fields=[2, 2, ["fd_web", 3, 0]])


def bicycle(*, tandem=False):
    def part(name, base, dx=0, dy=0, **extra):
        return dict(id=name, base=item(base), mount_dx=dx, mount_dy=dy, **extra)

    bike = dict(
        type="bicycle",
        owner="your_followers",
        posx=5,
        posy=6,
        faceDir=0,
        parts=[
            part("xlframe_vertical_2", "xlframe"),
            part("saddle_pedal", "saddle"),
            part("foot_pedals", "foot_crank"),
            part("wheel_bicycle", "wheel_bicycle", 1),
            part("wheel_bicycle_rear", "wheel_bicycle", -1),
            part(
                "basketsm_bike_rear", "bike_basket", -1, items=[item("rock", charges=1)]
            ),
        ],
    )
    if tandem:
        bike.update(type="bicycle_electric", name="Dawn", posx=11)
        battery = part("small_storage_battery", "small_storage_battery")
        battery["base"]["charges"] = 250
        bike["parts"].extend(
            [
                part("seat", "seat", 0, 1),
                part("wheel_mount_light_steerable", "wheel_mount_light", 1),
                part("engine_electric_tiny", "motor_tiny"),
                battery,
            ]
        )
    return bike


def river(position):
    return dict(
        id=2,
        name="River",
        abs_pos=position,
        attitude=3,
        my_fac="no_faction",
        myclass="NC_SCAVENGER",
        str_max=8,
        chatbin={"first_topic": "TALK_NPC_EVAC_SURVIVOR"},
        inv=[],
        body={"torso": {"hp_cur": 83, "hp_max": 87}},
    )


def occupied_bike(world, *, driving):
    """Seat the two actors using their original BN ids and absolute positions."""
    character(
        world / "test.sav",
        (2405, 2406, 0),
        turn=43200,
        in_vehicle=True,
        controlling_vehicle=driving,
    )
    friend = river([2405, 2407, 0])
    friend.update(in_vehicle=True, controlling_vehicle=False)
    overmap(world, npcs=[friend])
    bike = bicycle(tandem=True)
    bike.update(posx=5, engine_on=driving, velocity=500 if driving else 0)
    for part, actor in [(1, 1), (6, 2)]:
        bike["parts"][part].update(flags=1, passenger_id=actor)
    submap(world, vehicles=[bike])


def airborne(world):
    """An electric helicopter flies east two floors above a meadow."""

    def part(name, base, dx=0, **extra):
        return dict(id=name, base=item(base), mount_dx=dx, mount_dy=0, **extra)

    character(
        world / "test.sav",
        (2405, 2406, 2),
        turn=43200,
        in_vehicle=True,
        controlling_vehicle=True,
    )
    overmap(world)
    battery = part("storage_battery", "storage_battery", -1)
    battery["base"]["charges"] = 50_000
    craft = dict(
        type="SmallFlier1",
        name="Wasp",
        owner="your_followers",
        posx=5,
        posy=6,
        faceDir=0,
        velocity=358,
        engine_on=True,
        flying=True,
        parts=[
            part("frame_cross", "frame"),
            part("seat", "seat", flags=1, passenger_id=1),
            part("controls", "vehicle_controls"),
            part("frame_cross", "frame", -1),
            part("engine_electric_large", "motor_large", -1),
            part("small_civilian_rotors", "small_helicopter_rotor", -1),
            battery,
        ],
    )
    for z in range(3):
        terrain = [["t_open_air" if z else "t_grass", 144]]
        for tile_x in range(99, 103):
            for tile_y in range(99, 103):
                chunks = [
                    dict(version=30, coordinates=[x, y, z], terrain=terrain)
                    for x in (2 * tile_x, 2 * tile_x + 1)
                    for y in (2 * tile_y, 2 * tile_y + 1)
                ]
                if (tile_x, tile_y, z) == (100, 100, 2):
                    chunks[0]["vehicles"] = [craft]
                map_tile(world, tile_x, tile_y, z, chunks)


def cable_bikes(world):
    """The player can reach both bikes. The southern one alone has only 30 kJ."""
    character(
        world / "test.sav",
        (2405, 2405, 0),
        turn=43200,
        worn=[item("backpack")],
        inv=[
            item("jumper_cable"),
            item("jumper_cable_heavy"),
            item("light_battery_cell"),
        ],
    )
    bikes = []
    for name, y, charge in [("North", 4, 250), ("South", 6, 30)]:
        bike = bicycle(tandem=True)
        bike.update(name=name, posx=5, posy=y)
        # Keep the middle tile free for the survivor.
        bike["parts"] = [part for part in bike["parts"] if part["id"] != "seat"]
        battery = next(p for p in bike["parts"] if p["id"] == "small_storage_battery")
        battery["base"]["charges"] = charge
        bikes.append(bike)
    submap(world, terrain=[["t_pavement", 144]], vehicles=bikes)


def tank_part(name, base, **extra):
    return dict(id=name, base=base, mount_dx=0, mount_dy=0, **extra)


def tank_milk(world):
    """Two refrigerated tanks start alike. Only the southern one can stay on."""
    last_check = 7_905_600
    character(
        world / "test.sav",
        (2405, 2405, -1),
        turn=last_check + 600,
        worn=[item("backpack")],
        inv=[item("hose"), item("bottle_plastic")],
    )

    vehicles = []
    for name, y, charge in [("North", 4, 1), ("South", 6, 100)]:
        milk = item("milk", charges=12, active=True, rot=90, last_rot_check=last_check)
        battery = item("storage_battery", item("battery", charges=charge))
        vehicles.append(
            dict(
                type="none",
                name=name,
                posx=5,
                posy=y,
                faceDir=0,
                parts=[
                    tank_part("frame_vertical", item("frame")),
                    tank_part("fridgetank", item("fridgetank", milk), enabled=True),
                    tank_part("storage_battery", battery),
                ],
            )
        )
    # The underground garage stays at 42 + 22 °F (18 °C) irrespective of weather.
    submap(world, z=-1, temperature=22, vehicles=vehicles)


def tank_water(world):
    """Pour and siphon between three batches of water with different poison values."""
    character(
        world / "test.sav",
        (2405, 2405, 0),
        turn=7_905_600,
        worn=[item("backpack")],
        inv=[
            item("hose"),
            item("jug_plastic", item("water", charges=8, poison=4)),
            item("jug_plastic", item("water", charges=2, poison=2)),
        ],
    )
    tank = item("jerrycan", item("water", charges=12, poison=1))
    vehicle = dict(
        type="none",
        name="Cistern",
        posx=5,
        posy=4,
        faceDir=0,
        parts=[
            tank_part("frame_vertical", item("frame")),
            tank_part("tank_small", tank),
        ],
    )
    submap(world, vehicles=[vehicle])


def transport_border(world, *, bike):
    """A saddle on the surface or a powered bicycle and follower underground."""
    z = -1 if bike else 0
    position = (2339, 2405, z)
    if bike:
        character(world / "test.sav", position, turn=43200)
        friend = river([2340, 2407, z])
        overmap(world, npcs=[friend])
    else:
        horse = dict(
            typeid="mon_horse",
            pos_abs=[2340, 2405, z],
            hp=42,
            friendly=-1,
            inv=[item("rock")],
        )
        character(
            world / "test.sav",
            position,
            turn=43200,
            monsters=[horse],
            skills={"survival": 1},
            worn=[item("backpack")],
            inv=[item("horse_tack")],
        )
        overmap(world)
    # The vehicle begins on the last column of the first 12×12 submap.
    # Its leading wheel is in the next submap, still on the same side of the border.
    for x in range(97, 101):
        halves = [
            dict(
                version=30, coordinates=[2 * x + dx, 200, z], terrain=[["t_floor", 144]]
            )
            for dx in (0, 1)
        ]
        if bike and x == 97:
            halves[0]["vehicles"] = [bicycle(tandem=True)]
        map_tile(world, x, 100, z, halves)


def traps(root):
    for name in ["trap", "wheel", "hatch"]:
        world = root / name
        inventory = {}
        if name == "hatch":
            inventory = dict(worn=[item("backpack")], inv=[item("manhack_hatch")])
        character(world / "test.sav", (-7, -7, 0), **inventory)
    submap(root / "trap", -1, -1, traps=[[6, 5, "tr_nailboard"]])
    submap(
        root / "wheel",
        -1,
        -1,
        terrain=[["t_pavement", 144]],
        vehicles=[bicycle()],
        traps=[[7, 6, "tr_nailboard"]],
    )
    submap(root / "hatch", -1, -1, terrain=[["t_dirt", 144]])


def food_truck(world, *, second_pair=False):
    """Keep one apple in each cargo part and one in the survivor's pack."""

    def part(name, x, base=None, **state):
        return dict(id=name, mount_dx=x, mount_dy=0, base=base or item(name), **state)

    def apple():
        return item("apple", charges=1)

    character(
        world / "test.sav",
        (-7, -7, 0),
        turn=3_931_200,
        worn=[item("backpack")],
        inv=[apple()],
    )
    truck = dict(
        type="food_truck",
        posx=5,
        posy=6,
        faceDir=0,
        parts=[
            part("xlframe_vertical_2", 0, item("xlframe")),
            part(
                "small_storage_battery", 0, item("small_storage_battery", charges=100)
            ),
            part("minifridge", 0, enabled=True, items=[apple()]),
            part("xlframe_vertical_2", 1, item("xlframe")),
            part("minifreezer", 1, enabled=False, items=[apple()]),
            part("xlframe_vertical_2", 2, item("xlframe")),
            part("basketsm_bike_rear", 2, item("bike_basket"), items=[apple()]),
        ],
    )
    if second_pair:
        truck["parts"].extend(
            [
                part("xlframe_vertical_2", 3, item("xlframe")),
                part("minifridge", 3, enabled=False, items=[apple()]),
                part("xlframe_vertical_2", 4, item("xlframe")),
                part("minifreezer", 4, enabled=True, items=[apple()]),
            ]
        )
    submap(world, -1, -1, terrain=[["t_pavement", 144]], vehicles=[truck])


def double_decker(world):
    """A short bus with two decks. The survivor stands on its stairs."""

    def part(name, base, x, y, z, **state):
        return dict(
            id=name, base=item(base), mount_dx=x, mount_dy=y, mount_dz=z, **state
        )

    character(world / "test.sav", (-6, -6, 0), turn=43200)
    parts = []
    for x in range(4):
        for y in range(2):
            decks = [("aisle_horizontal", "sheet_metal", {})] * 2
            if x == 0:
                stored = dict(items=[item("rock")]) if y == 0 else {}
                decks = [("seat", "seat", {}), ("trunk_floor", "cargo_aisle", stored)]
            elif (x, y) == (2, 1):
                decks = [
                    ("vehicle_stairs", "vehicle_stairs", {}),
                    ("vehicle_stair_landing", "vehicle_stairs", {}),
                ]
            for z, (name, base, state) in enumerate(decks):
                parts.append(part("frame_horizontal_2", "frame", x, y, z))
                parts.append(part(name, base, x, y, z, **state))
    bus = dict(
        type="bus_double_decker",
        name="Twins",
        posx=4,
        posy=5,
        faceDir=0,
        pivot=[0, 0, 0],
        parts=parts,
    )
    submap(world, -1, -1, terrain=[["t_pavement", 144]], vehicles=[bus])
    # BN does not save a floor of open air. The overmap says what is there.
    ground = ["empty_rock"] * 10 + ["field"] + ["open_air"] * 10
    write(world / "o.-1.-1", dict(layers=[[[name, 180 * 180]] for name in ground]))


def zombie():
    return dict(
        typeid="mon_zombie",
        pos_abs=[2400, 2401, 0],
        effects={
            "stunned": {
                "12": dict(eff_type="stunned", bp="num_bp", duration=7, intensity=1)
            }
        },
        hp=41,
        speed=73,
        special_attacks={
            "GRAB": dict(cooldown=0, enabled=False),
            "bite": dict(cooldown=4, enabled=True),
        },
    )


def shield(world):
    """An equipped, damaged riot shield and a spare share the same item type."""
    monster = dict(
        typeid="mon_zombie",
        pos_abs=[3, 2, 0],
        hp=41,
        speed=100,
        special_attacks={
            attack: dict(cooldown=0, enabled=False)
            for attack in ("GRAB", "bite", "scratch")
        },
    )
    character(
        world / "test.sav",
        (2, 2, 0),
        monsters=[monster],
        turn=43200,
        skills={"melee": {"level": 10}},
        worn=[
            item("shield_riot", damaged=2000, item_vars={"lateral": "2"}),
            item("backpack"),
        ],
        inv=[item("shield_riot"), item("greatclub_wood")],
    )
    submap(world, 0, 0)


def effect(name, duration, intensity=1, bp="num_bp", index=12):
    return {
        str(index): dict(
            eff_type=name,
            bp=bp,
            duration=duration,
            intensity=intensity,
            start_turn=1234,
        )
    }


def effects(world):
    """An adjacent zombie stays visible during blindness but cannot act while stunned."""

    monster = dict(
        typeid="mon_zombie",
        pos_abs=[3, 2, 0],
        hp=41,
        speed=73,
        effects=dict(
            webbed=effect("webbed", 1, 3),
            blind=effect("blind", 5),
            stunned=effect("stunned", 20),
            smoke=effect("smoke", 4),
        ),
    )
    character(
        world / "test.sav",
        (2, 2, 0),
        monsters=[monster],
        turn=43200,
        effects=dict(
            webbed=effect("webbed", 1, 2),
            blind=effect("blind", 2),
            invisibility=effect("invisibility", 4),
            corroding=effect("corroding", 9, 2, "hand_l", 6),
            fungus=effect("fungus", 60, 2),
            deaf=effect("deaf", 5),
        ),
    )
    submap(world, 0, 0)


def modifiers(world):
    """An antitoxin wears off while crossing a two-floor clinic."""
    effects = {
        key: {"12": dict(eff_type=key, bp=12, duration=duration, intensity=level)}
        for key, duration, level in [
            ("antitoxin", 2, 1),
            ("adrenaline", 3, 1),
            ("paralyzepoison", 10, 6),
        ]
    }
    character(world / "test.sav", (2, 2, -1), turn=43200, effects=effects)
    for z, stairs in [(-1, "t_stairs_up"), (0, "t_stairs_down")]:
        submap(world, 0, 0, z, terrain=[["t_floor", 26], stairs, ["t_floor", 117]])


def symptoms(world):
    """Keep the first cough suppressed, then inhale smoke for one more turn."""
    character(
        world / "test.sav",
        turn=43198,
        effects={
            key: {"12": dict(eff_type=key, bp=12, duration=turns, intensity=1)}
            for key, turns in (("cough_suppress", 1), ("smoke", 2))
        },
    )
    submap(world)


def last_filter(world):
    """Spend the final gas mask charge while a separate hood protects the eyes."""
    character(
        world / "test.sav",
        (5, 5, 0),
        turn=43200,
        worn=[item("mask_gas", charges=1), item("hood_fsurvivor")],
    )
    submap(world, 0, 0, fields=[5, 5, ["fd_fungal_haze", 1, 0]])


def fungus(world):
    """Haze converts the ant while fungicidal gas harms a stunned fungal zombie."""

    character(
        world / "test.sav",
        (5, 5, 0),
        turn=43200,
        worn=[item("backpack")],
        inv=[item("antifungal", charges=5), item("fungicide", charges=400)],
        effects=dict(
            fungus=effect("fungus", 3601), spores=effect("spores", 540, 2, "torso", 0)
        ),
        monsters=[
            dict(typeid="mon_ant", pos_abs=[2, 2, 0], hp=17, speed=100),
            dict(
                typeid="mon_zombie_fungus",
                pos_abs=[8, 8, 0],
                hp=60,
                effects=dict(stunned=effect("stunned", 20)),
            ),
        ],
    )
    submap(
        world,
        0,
        0,
        fields=[2, 2, ["fd_fungal_haze", 1, 0], 8, 8, ["fd_fungicidal_gas", 2, 0]],
    )


def parasites(world):
    """Cross the bloodworm thirst tick, treat four species, then eat an apple."""
    character(
        world / "test.sav",
        (2, 2, 0),
        turn=43199,
        thirst=30,
        worn=[item("backpack")],
        inv=[item("antiparasitic", charges=2), item("apple")],
        effects={
            name: {"12": dict(eff_type=name, bp=12, duration=1, intensity=1)}
            for name in ("tapeworm", "bloodworms", "brainworms", "paincysts")
        },
    )
    submap(world, 0, 0)


def illness(world):
    """Follow overlapping doses and a tapeworm through a two-floor clinic."""

    def effect(name, seconds, bp=12):
        return {str(bp): dict(eff_type=name, bp=bp, duration=seconds, intensity=1)}

    character(
        world / "test.sav",
        (2, 2, -1),
        turn=43202,
        healthy=14,
        worn=[item("backpack")],
        inv=[item("antiparasitic", charges=2), item("strong_antibiotic", charges=2)],
        effects=dict(
            bite=effect("bite", 57, 4),
            foodpoison=effect("foodpoison", 25),
            tapeworm=effect("tapeworm", 1),
            weak_antibiotic=effect("weak_antibiotic", 100),
            antibiotic=effect("antibiotic", 7),
            strong_antibiotic=effect("strong_antibiotic", 2),
            recover=effect("recover", 1000),
        ),
    )
    for z, stairs in [(-1, "t_stairs_up"), (0, "t_stairs_down")]:
        submap(world, 0, 0, z, terrain=[["t_floor", 26], stairs, ["t_floor", 117]])


def followup(world):
    """Give Uyen her supplies and preserve her next local mission."""
    character(
        world / "test.sav",
        active_missions=[7],
        values={"npctalk_var_counter_refugee_center_refugee_happiness": "5"},
        inv=[item("bandages", charges=30)],
    )
    submap(world)
    job = dict(
        uid=7,
        type_id="MISSION_REFUGEE_Uyen_2",
        npc_id=2,
        player_id=1,
        status="in_progress",
        deadline=0,
        follow_up="MISSION_REFUGEE_Uyen_3",
    )
    write(world / "master.gsav", dict(active_missions=[job]))
    giver = dict(
        id=2,
        name="Uyen",
        abs_pos=[2401, 2400, 0],
        my_fac="no_faction",
        myclass="NC_SCAVENGER",
        attitude=1,
        str_max=9,
        inv=[],
        chatbin=dict(first_topic="TALK_NPC_EVAC_SURVIVOR", missions_assigned=[7]),
        body=dict(torso=dict(hp_cur=83, hp_max=87)),
    )
    overmap(world, npcs=[giver])


def native_job(
    world, x, kind, *, profession="NC_SCAVENGER", next_uid=8, files=(), **terms
):
    """Associate one real master record with the survivor and the adjacent giver."""
    drive = item("usb_drive")
    if files:
        drive["contents"] = dict(items=list(files))
    character(
        world / "test.sav",
        (x, 2400, 0),
        turn=43200,
        active_mission=7,
        active_missions=[7],
        worn=[item("jacket_leather")],
        inv=[drive] if kind == "GET_SOFTWARE" else [],
    )
    record = dict(
        uid=7,
        type_id="MISSION_" + kind,
        npc_id=2,
        player_id=1,
        status="in_progress",
        deadline=0,
        monster_kill_goal=-1,
        target=[100, 100, 0],
        **terms,
    )
    write(
        world / "master.gsav", dict(next_mission_id=next_uid, active_missions=[record])
    )
    neighbor(world, x, profession, missions_assigned=[7])


def neighbor(world, x, profession, **jobs):
    giver = dict(
        id=2,
        name="Neighbor",
        abs_pos=[x - 1, 2400, 0],
        my_fac="no_faction",
        myclass=profession,
        attitude=1,
        str_max=9,
        inv=[],
        chatbin=dict(first_topic="TALK_NPC_EVAC_SURVIVOR", **jobs),
        body=dict(torso=dict(hp_cur=83, hp_max=87)),
    )
    overmap(world, npcs=[giver])


def hunted(world):
    """BN has already recorded the designated kill but has not paid for it."""
    native_job(
        world,
        2404,
        "KILL_JABBERWOCK",
        step=1,
        value=200000,
        kill_count_to_reach=0,
        follow_up="MISSION_KILL_100_Z",
    )
    submap(world)


def unfinished_hunt(world):
    """The giver wants 100 new kills. Sixteen preceded the assignment."""
    character(
        world / "test.sav",
        (2404, 2400, 0),
        turn=43200,
        kills={"mon_zombie": 115},
        active_mission=7,
        active_missions=[7],
        skills={"speech": 2},
    )
    submap(world)
    record = dict(
        uid=7,
        type_id="MISSION_KILL_100_Z",
        npc_id=2,
        player_id=1,
        status="in_progress",
        value=250000,
        deadline=0,
        monster_species="ZOMBIE",
        monster_kill_goal=100,
        kill_count_to_reach=116,
        target=[109, 103, 0],
        follow_up="MISSION_RECRUIT_TRACKER",
    )
    write(world / "master.gsav", dict(next_mission_id=8, active_missions=[record]))
    giver = dict(
        id=2,
        name="Neighbor",
        abs_pos=[2403, 2400, 0],
        my_fac="no_faction",
        myclass="NC_SCAVENGER",
        attitude=1,
        str_max=9,
        int_max=8,
        per_max=8,
        skills={"speech": 2},
        op_of_u=dict(trust=5, value=0, fear=0, anger=0, owed=97),
        inv=[],
        chatbin=dict(
            first_topic="TALK_NPC_EVAC_SURVIVOR",
            missions_assigned=[7],
            mission_selected=7,
        ),
        body=dict(torso=dict(hp_cur=83, hp_max=87)),
    )
    overmap(world, npcs=[giver])


def animal_jobs(dest):
    """An active hunt and two rescues with the original mission tags on the animals."""
    jobs = [
        ("wolves", "ISHERWOOD_JESSE_1", "forest_thick", "mon_wolf", 4, None),
        ("cats", "ISHERWOOD_CLAIRE_3", "cabin_isherwood", "mon_cat", 3, "chicken_cage"),
        ("dog", "RESCUE_DOG", "house_33_west", "mon_dog", 1, "dog_whistle"),
        ("dog_stairs", "RESCUE_DOG", "house_33_west", "mon_dog", 1, "dog_whistle"),
    ]
    for name, mission, terrain, kind, size, tool in jobs:
        world = dest / name
        positions = [(2406, 2405, 0), (2408, 2405, 0), (2409, 2406, 0), (2408, 2408, 0)]
        actors = [
            dict(
                typeid=kind,
                pos_abs=pos,
                mission_id=7,
                friendly=-1 if mission == "RESCUE_DOG" else 0,
                hp=1 if name == "wolves" else 10,
                speed=1,
            )
            for pos in positions[:size]
        ]
        if name == "dog_stairs":
            actors[0]["speed"] = 100
            actors.append(pet_dog((2405, 2406, 0), 20))
        character(
            world / "test.sav",
            (2405, 2405, 0),
            monsters=actors,
            turn=43200,
            str_max=12,
            dex_max=12,
            skills=dict(melee=6, unarmed=6),
            active_mission=7,
            active_missions=[7],
            worn=[item("backpack")],
            inv=[item(tool)] if tool else [],
        )
        job = dict(
            uid=7,
            type_id="MISSION_" + mission,
            npc_id=2,
            player_id=1,
            status="in_progress",
            value=50000 if name == "wolves" else 100000,
            target=[100, 100, 0],
            step=0,
            deadline=0,
            follow_up="MISSION_ISHERWOOD_JESSE_2"
            if name == "wolves"
            else "MISSION_NULL",
        )
        write(world / "master.gsav", dict(next_mission_id=8, active_missions=[job]))
        keeper = dict(
            id=2,
            name="Keeper",
            abs_pos=[2404, 2405, 0],
            my_fac="no_faction",
            myclass="NC_SCAVENGER",
            attitude=1,
            str_max=9,
            inv=[],
            chatbin=dict(
                first_topic="TALK_NPC_EVAC_SURVIVOR",
                missions_assigned=[7],
                mission_selected=7,
            ),
            body=dict(torso=dict(hp_cur=82, hp_max=82)),
        )
        layers = [[["field", 180 * 180]]] * 21
        layers[10] = [["field", 18100], [terrain, 1], ["field", 14299]]
        write(world / "o.0.0", dict(layers=layers, npcs=[keeper]))
        if name == "dog_stairs":
            dog_floors(world)
        else:
            submap(world)


def pet_dog(position, hp, **orders):
    return dict(
        typeid="mon_dog",
        pos_abs=position,
        hp=hp,
        speed=100,
        friendly=-1,
        effects=dict(pet=effect("pet", 1), **orders),
    )


def dog_floors(world, *, blocked=False):
    submap(world, terrain=[["t_floor", 65], "t_stairs_up", ["t_floor", 78]])
    # Keep a separate floor square for the parked map's initial position.
    upper = (
        ["t_floor", ["t_rock", 64], "t_stairs_down", ["t_rock", 78]]
        if blocked
        else [["t_floor", 65], "t_stairs_down", ["t_floor", 78]]
    )
    submap(world, z=1, terrain=upper)


def stair_dogs(dest):
    """Test a timed pause, a tied dog and two versions of the same landing."""
    waiting = [
        pet_dog((2406, 2405, 0), 20, ai_waiting=effect("ai_waiting", 2)),
        pet_dog((2405, 2406, 0), 21, tied=effect("tied", 1)),
    ]
    on_stairs = [pet_dog((2405, 2405, 1), 22)]
    for name, dogs in [
        ("dog_waiting", waiting),
        ("dog_landing", on_stairs),
        ("dog_blocked", on_stairs),
    ]:
        world = dest / name
        character(
            world / "test.sav",
            (2405, 2405, 0),
            monsters=dogs,
            turn=43200,
            worn=[item("backpack")],
            inv=[item("dog_whistle")],
        )
        dog_floors(world, blocked=name == "dog_blocked")


def leash_dogs(dest):
    """One pet has its original rope. A friendly dog without a pet tag cannot use one."""
    pet = pet_dog((2406, 2405, 0), 20)
    pet["unique_name"] = "Juniper"
    stray = dict(typeid="mon_dog", pos_abs=[2405, 2406, 0], hp=21, friendly=-1)
    tied = pet_dog(
        (2404, 2404, 0), 22, tied=effect("tied", 1), leashed=effect("leashed", 1)
    )
    tied.update(unique_name="Rye", tied_item=item("rope_6"))
    for name, dogs, items in [
        ("dog_leash", [pet, stray], ["rope_6", "rope_6_plastic"]),
        ("dog_tied", [tied], []),
        ("dog_no_rope", [pet], ["string_36"]),
    ]:
        world = dest / name
        character(
            world / "test.sav",
            (2405, 2405, 0),
            monsters=dogs,
            turn=43200,
            worn=[item("backpack")],
            inv=[item(kind) for kind in items],
        )
        submap(world)


def pet_pushes(dest):
    """Try an empty tile, a wall, another dog, a tether and a diagonal drone."""
    for name in ["push_dog", "push_wall", "push_occupied", "push_tied", "push_drone"]:
        world = dest / name
        animal = pet_dog((2406, 2405, 0), 20)
        animal["unique_name"] = "Cedar"
        if name == "push_drone":
            animal = dict(
                typeid="mon_manhack",
                pos_abs=(2406, 2406, 0),
                hp=8,
                speed=100,
                friendly=-1,
                unique_name="Scout",
            )
        elif name == "push_tied":
            animal["effects"].update(
                tied=effect("tied", 1), leashed=effect("leashed", 1)
            )
            animal["tied_item"] = item("rope_6")
        companions = [animal]
        if name == "push_occupied":
            companions.append(pet_dog((2407, 2405, 0), 21))
        character(world / "test.sav", (2405, 2405, 0), companions, turn=43200)
        if name == "push_wall":
            submap(world, terrain=[["t_floor", 67], "t_rock", ["t_floor", 76]])
        else:
            submap(world)


def pet_orders(dest):
    """Only the western drone has an individual order in the second save."""
    pet = pet_dog((2406, 2405, 0), 20)
    pet["unique_name"] = "Cedar"
    friend = dict(typeid="mon_dog", pos_abs=[2405, 2404, 0], hp=21, friendly=-1)
    scout = dict(
        typeid="mon_manhack",
        pos_abs=[2404, 2405, 0],
        hp=8,
        friendly=-1,
        unique_name="Scout",
    )
    echo = dict(
        typeid="mon_manhack",
        pos_abs=[2405, 2406, 0],
        hp=8,
        friendly=-1,
        unique_name="Echo",
        effects=dict(pet=effect("pet", 1)),
    )
    for name in ["pet_orders", "pet_docile"]:
        world = dest / name
        if name == "pet_docile":
            quiet = effect("docile", 1)
            quiet["12"]["permanent"] = True
            scout["effects"] = dict(docile=quiet)
        character(
            world / "test.sav",
            (2405, 2405, 0),
            monsters=[pet, friend, scout, echo],
            turn=43200,
            worn=[item("backpack")],
            inv=[item("rope_6"), item("rope_6_plastic")],
        )
        submap(world)


def pet_bags(dest):
    """Offer bags with and without spare storage, then unload a packed dog."""
    for name in ["pet_bag", "pet_bag_room", "pet_packed"]:
        world = dest / name
        dog = pet_dog(
            (2406, 2405, 0), 20, tied=effect("tied", 1), leashed=effect("leashed", 1)
        )
        dog.update(unique_name="Cedar", tied_item=item("rope_6_plastic"))
        worn = [item("backpack")]
        inventory = [item("fanny"), item("purse")]
        if name == "pet_bag_room":
            # The waist pack can hold the purse if the backpack comes off.
            worn.append(inventory.pop(0))
        elif name == "pet_packed":
            dog.update(storage_item=item("fanny"), inv=[item("rock"), item("rope_6")])
            dog["effects"]["has_bag"] = effect("has_bag", 1)
            inventory = []
        character(
            world / "test.sav",
            (2405, 2405, 0),
            monsters=[dog],
            turn=43200,
            worn=worn,
            inv=inventory,
        )
        submap(world)


def pet_stash_activities(dest):
    """Continue an ordered BN transfer with debt, credit, or a newly filled pack."""
    for name in ["pet_pending", "pet_cancel", "pet_spill"]:
        world = dest / name
        dog = pet_dog(
            (2406, 2405, 0),
            20,
            has_bag=effect("has_bag", 1),
            ai_waiting=effect("ai_waiting", 4),
        )
        dog.update(unique_name="Cedar", storage_item=item("fanny"))
        if name == "pet_spill":
            dog["inv"] = [item("rock", charges=1) for _ in range(12)]
        # Reference order differs from inventory order. Both use physical BN ids.
        queue = dict(
            relpos=[1, 0, 0], items=[[2213, 1, 112], [2212, 7, 101], [2211, 1, 118]]
        )
        job = dict(
            type="ACT_STASH", actor=dict(actor_type="ACT_STASH", actor_data=queue)
        )
        character(
            world / "test.sav",
            (2405, 2405, 0),
            monsters=[dog],
            turn=43200,
            worn=[item("backpack")],
            moves=92 if name == "pet_spill" else -8,
            activity=job,
            inv=[
                item("rope_6", id=2211, charges=1),
                item("9mm", id=2212, charges=50),
                item("rock", id=2213, charges=1),
            ],
        )
        submap(world)


def pet_stacks(dest):
    """One pack can carry a mix of stacks. The other has only 250 ml left."""
    for name in ["pet_multi", "pet_limited"]:
        world = dest / name
        dog = pet_dog((2406, 2405, 0), 20, has_bag=effect("has_bag", 1))
        dog.update(unique_name="Cedar", storage_item=item("fanny"))
        inventory = [item("bandages", charges=3)]
        if name == "pet_limited":
            dog["inv"] = [item("rock", charges=1) for _ in range(11)]
            inventory.append(item("rope_6", charges=1))
        else:
            inventory.extend([item("9mm", charges=50), item("rock", charges=1)])
        character(
            world / "test.sav",
            (2405, 2405, 0),
            monsters=[dog],
            turn=43200,
            worn=[item("backpack"), item("jacket_leather")],
            inv=inventory,
        )
        submap(world)


def pet_storage(dest):
    """Exercise loose inventory beside a tether and a separate 3 L waist pack."""
    for name in ["pet_stash", "pet_full"]:
        world = dest / name
        dog = pet_dog(
            (2406, 2405, 0),
            20,
            tied=effect("tied", 1),
            leashed=effect("leashed", 1),
            has_bag=effect("has_bag", 1),
        )
        dog.update(
            unique_name="Cedar",
            tied_item=item("rope_6_plastic"),
            storage_item=item("fanny"),
        )
        if name == "pet_full":
            dog["inv"] = [item("rock", charges=1) for _ in range(12)]
        character(
            world / "test.sav",
            (2405, 2405, 0),
            monsters=[dog],
            turn=43200,
            worn=[item("jacket_leather")],
            inv=[item("rock", charges=1), item("rope_6", charges=1)],
        )
        submap(world)


def led_stairs(dest):
    """A held lead can span either staircase. A released lead stays below."""
    for name in ["led_up", "led_down", "led_loose"]:
        z = int(name == "led_down")
        world = dest / name
        dog = pet_dog(
            (2406, 2405, z),
            20,
            leashed=effect("leashed", 1),
            led_by_leash=effect("led_by_leash", 1),
        )
        dog.update(unique_name="Cedar", tied_item=item("rope_6"))
        for effect_data in dog["effects"].values():
            effect_data["12"]["permanent"] = True
        character(
            world / "test.sav",
            (2405, 2405, z),
            monsters=[dog],
            turn=43200,
            worn=[item("backpack")],
            inv=[],
        )
        dog_floors(world)


def pet_armor(dest):
    """Keep a bag and tether separate from two suits of quadruped armor."""
    leather = "leather_armor_small_quadruped"
    for name in ["pet_armor", "pet_armored", "pet_burdened"]:
        world = dest / name
        dog = pet_dog(
            (2406, 2405, 0), 20, tied=effect("tied", 1), leashed=effect("leashed", 1)
        )
        dog.update(unique_name="Cedar", tied_item=item("rope_6_plastic"))
        carried = [item(leather)]
        if name == "pet_burdened":
            dog["inv"] = [item("rock", charges=1) for _ in range(12)]
        else:
            dog.update(storage_item=item("fanny"), inv=[item("rock", charges=1)])
            dog["effects"]["has_bag"] = effect("has_bag", 1)
            if name == "pet_armored":
                dog["armor_item"] = item(leather, item_vars={"pet_armor": "true"})
                dog["effects"]["monster_armor"] = effect("monster_armor", 1)
                carried = []
            else:
                carried.insert(0, item("kevlar_armor_small_quadruped"))
        character(
            world / "test.sav",
            (2405, 2405, 0),
            monsters=[dog],
            turn=43200,
            worn=[item("backpack")],
            inv=carried,
        )
        submap(world)


def pet_meals(dest):
    """Carry two separate dog meals and a portion that only a cat will eat."""
    for name in ["pet_meal", "pet_fed", "pet_diet"]:
        world = dest / name
        dog = pet_dog(
            (2406, 2405, 0), 20, tied=effect("tied", 1), leashed=effect("leashed", 1)
        )
        dog.update(unique_name="Cedar", tied_item=item("rope_6_plastic"))
        if name == "pet_fed":
            dog["effects"]["well_fed"] = effect("well_fed", 1800)
        carried = [item("catfood")]
        if name != "pet_diet":
            carried.extend([item("dogfood"), item("dogfood")])
        character(
            world / "test.sav",
            (2405, 2405, 0),
            monsters=[dog],
            turn=43200,
            worn=[item("backpack")],
            inv=carried,
        )
        submap(world)


def pet_games(dest):
    """An unstarted game and the same partially played game active or paused."""
    for name in ["pet_play", "pet_playing", "pet_paused"]:
        world = dest / name
        dog = pet_dog(
            (2406, 2405, 0), 20, tied=effect("tied", 1), leashed=effect("leashed", 1)
        )
        dog.update(unique_name="Cedar", tied_item=item("rope_6_plastic"))
        job = dict(
            type="ACT_PLAY_WITH_PET",
            actor=None,
            monsters=[dict(monster_at=[6, 5, 0])],
            str_values=["Cedar"],
            moves_total=5000,
            moves_left=4000,
        )
        player = dict(
            id=1,
            name="CRT Explorer",
            abs_pos=[2405, 2405, 0],
            str_max=8,
            dex_max=8,
            int_max=8,
            per_max=8,
            stamina=8000,
        )
        if name != "pet_play":
            dog.update(pet_bond_level=1)
            dog["effects"].update(
                ai_waiting=effect("ai_waiting", 40),
                pet_bonding=effect("pet_bonding", 28790),
            )
            if name == "pet_paused":
                player["backlog"] = [job]
            else:
                player["activity"] = job
        write(
            world / "test.sav",
            dict(turn=43200, levx=200, levy=200, player=player, active_monsters=[dog]),
        )
        submap(world)


def pet_lessons(dest):
    """A new lesson, the end of a paused lesson and a bonded dog's final level."""
    for name in ["pet_train", "pet_lesson", "pet_bonded"]:
        world = dest / name
        dog = pet_dog(
            (2406, 2405, 0),
            30,
            tied=effect("tied", 1),
            leashed=effect("leashed", 1),
            well_fed=effect("well_fed", 86400),
        )
        dog.update(unique_name="Cedar", tied_item=item("rope_6_plastic"))
        player = dict(
            id=1,
            name="CRT Explorer",
            abs_pos=[2405, 2405, 0],
            str_max=8,
            dex_max=8,
            int_max=8,
            per_max=8,
            stamina=8000,
            skills=dict(survival=dict(level=5 if name == "pet_bonded" else 10)),
        )
        if name != "pet_train":
            job = dict(
                type="ACT_TRAIN_PET",
                actor=None,
                monsters=[dict(monster_at=[6, 5, 0])],
                str_values=["Cedar"],
                moves_total=360000,
                moves_left=100,
            )
            dog["effects"]["ai_waiting"] = effect("ai_waiting", 1)
            if name == "pet_lesson":
                player["backlog"] = [job]
            else:
                dog.update(training_level=2, pet_bond_level=10, bonded_character_id=1)
                player["activity"] = job
        write(
            world / "test.sav",
            dict(turn=43200, levx=200, levy=200, player=player, active_monsters=[dog]),
        )
        submap(world)


def horde(world):
    """Two injured masters share a name. Only the southern one has the job UID."""
    monsters = [
        dict(
            typeid="mon_zombie_master",
            pos_abs=position,
            hp=1,
            speed=1,
            mission_id=uid,
            unique_name="Demonic Soul",
        )
        for uid, position in [(-1, [2406, 2405, 0]), (7, [2405, 2406, 0])]
    ]
    character(
        world / "test.sav",
        (2405, 2405, 0),
        monsters=monsters,
        turn=43200,
        str_max=12,
        dex_max=12,
        skills=dict(melee=6, unarmed=6),
        active_mission=7,
        active_missions=[7],
    )
    job = dict(
        uid=7,
        type_id="MISSION_KILL_HORDE_MASTER",
        npc_id=2,
        player_id=1,
        status="in_progress",
        deadline=0,
        value=250000,
        target=[100, 100, 0],
        step=0,
        follow_up="MISSION_NULL",
    )
    write(world / "master.gsav", dict(next_mission_id=8, active_missions=[job]))
    hunter = dict(
        id=2,
        name="Hunter",
        abs_pos=[2404, 2405, 0],
        my_fac="your_followers",
        myclass="NC_SCAVENGER",
        attitude=3,
        str_max=9,
        inv=[],
        chatbin=dict(
            first_topic="TALK_NPC_EVAC_SURVIVOR",
            missions_assigned=[7],
            mission_selected=7,
        ),
        body=dict(torso=dict(hp_cur=82, hp_max=82)),
    )
    layers = [[["field", 180 * 180]]] * 21
    layers[10] = [["field", 18100], ["forest", 1], ["field", 14299]]
    write(world / "o.0.0", dict(layers=layers, npcs=[hunter]))
    submap(world)


def east_road(world, end, *, cat_cabin=None):
    """Keep both edges of each saved neighborhood passable on the way east,
    bordered by saved rock so generated fields neither scatter items nor let
    fleeing cats escape the road corridor."""
    for x in range(98, end + 3):
        for y in range(98, 103):
            if y == 100 and 100 <= x <= end:
                continue
            border = [
                dict(
                    version=30,
                    coordinates=[2 * x + dx, 2 * y + dy, 0],
                    terrain=[["t_rock", 144]],
                )
                for dy in (0, 1)
                for dx in (0, 1)
            ]
            map_tile(world, x, y, 0, border)
    for x in range(100, end + 1):
        cells = [
            dict(
                version=30,
                coordinates=[2 * x + dx, 200 + dy, 0],
                terrain=[["t_floor", 144]],
            )
            for dy in (0, 1)
            for dx in (0, 1)
        ]
        if x == cat_cabin:
            # Pending spawn in the southeast submap, tagged with Claire's UID.
            cells[3]["spawns"] = [["mon_cat", 1, 8, 10, -1, 7, False, "NONE"]]
        map_tile(world, x, 100, 0, cells)


def captured_cat():
    """BN stores the full monster as a JSON string in the carrier's item variables."""
    cat = dict(
        typeid="mon_cat",
        mission_id=7,
        pos_abs=[2684, 2422, 0],
        hp=12,
        speed=150,
        friendly=0,
        dead=False,
        special_attacks=dict(scratch=dict(cooldown=0, enabled=True)),
        inv=[],
    )
    return item(
        "chicken_cage",
        item_vars=dict(
            contained_json=json.dumps(cat),
            contained_name="shorthair cat",
            name="chicken cage holding shorthair cat",
            weight="4250000",
        ),
    )


def road_job(
    world, mission, keeper, surface, *, follow_up="NULL", cities=(), cat_stage=None
):
    """A reserved job or an accepted cat rescue along the same walkable road."""
    start = (2683, 2421, 0) if cat_stage == "caged" else (2410, 2411, 0)
    player = dict(worn=[item("backpack")])
    job = dict(
        uid=7,
        type_id="MISSION_" + mission,
        npc_id=2,
        player_id=-1,
        status="yet_to_start",
        deadline=0,
        target_npc_id=-1,
        follow_up="MISSION_" + follow_up,
    )
    contact = dict(
        name=keeper,
        id=2,
        abs_pos=[2409, 2411, 0],
        my_fac="no_faction",
        myclass="NC_SCAVENGER",
        attitude=1,
        str_max=9,
        inv=[],
        chatbin=dict(
            first_topic="TALK_NPC_EVAC_SURVIVOR", missions=[7], mission_selected=7
        ),
        body=dict(torso=dict(hp_cur=43, hp_max=87)),
    )
    if cat_stage is not None:
        cage = captured_cat() if cat_stage == "caged" else item("chicken_cage")
        player.update(active_mission=7, active_missions=[7], inv=[cage])
        job.update(player_id=1, status="in_progress", target=[111, 100, 0])
        chat = contact["chatbin"]
        chat["missions_assigned"] = chat.pop("missions")
    character(world / "test.sav", start, turn=43200, **player)
    write(world / "master.gsav", dict(next_mission_id=8, active_missions=[job]))
    layers = [[["field", 180 * 180]]] * 21
    layers[10] = surface
    write(world / "o.0.0", dict(layers=layers, npcs=[contact], cities=cities))
    east_road(world, 116, cat_cabin=111 if cat_stage == "assigned" else None)


def pack_jobs(dest):
    """The cabin and forest share a road but have different search ranges."""
    surface = [
        ["field", 18111],
        ["cabin_isherwood_north", 1],
        ["field", 4],
        ["forest_thick", 1],
        ["field", 14283],
    ]
    road_job(dest / "cats_road", "ISHERWOOD_CLAIRE_3", "Claire", surface)
    for stage in ("assigned", "caged"):
        road_job(
            dest / f"cats_{stage}",
            "ISHERWOOD_CLAIRE_3",
            "Claire",
            surface,
            cat_stage=stage,
        )
    road_job(
        dest / "wolves_road",
        "ISHERWOOD_JESSE_1",
        "Jesse",
        surface,
        follow_up="ISHERWOOD_JESSE_2",
    )


def city_jobs(dest):
    """The larger city's bounds win even with a house in the nearer town."""
    cities = [
        dict(x=105, y=100, size=1, name="Hill"),
        dict(x=113, y=100, size=3, name="Garden"),
    ]
    surface = [
        ["field", 18105],
        ["house_01", 1],
        ["field", 10],
        ["house_33_west", 1],
        ["field", 14283],
    ]
    road_job(dest / "city_dog", "RESCUE_DOG", "Keeper", surface, cities=cities)
    road_job(
        dest / "city_mother", "KILL_ZOMBIE_MOM", "Neighbor", surface, cities=cities
    )
    center = [[name, count] for name, count in surface]
    center[3][0] = "houseboat"
    road_job(dest / "city_center", "RESCUE_DOG", "Keeper", center, cities=cities)


def tracker(world, *, forest=False):
    """The next free id belongs to a gunslinger who is not on the map yet."""
    character(
        world / "test.sav",
        (2410, 2411, 0),
        turn=43200,
        followers=[2],
        worn=[item("jacket_leather")],
        inv=[item("badge_deputy")],
    )
    job = dict(
        uid=3,
        type_id="MISSION_RECRUIT_TRACKER",
        npc_id=2,
        player_id=-1,
        status="yet_to_start",
        deadline=0,
        value=70000,
        target=[-(2**31)] * 3,
        target_npc_id=-1,
        follow_up="MISSION_KILL_HORDE_MASTER",
    )
    write(world / "master.gsav", dict(next_mission_id=4, active_missions=[job]))
    hunter = dict(
        id=2,
        name="Hunter",
        abs_pos=[2409, 2411, 0],
        my_fac="your_followers",
        myclass="NC_SCAVENGER",
        attitude=3,
        str_max=9,
        inv=[],
        chatbin=dict(
            first_topic="TALK_NPC_EVAC_SURVIVOR", missions=[3], mission_selected=3
        ),
        body=dict(torso=dict(hp_cur=82, hp_max=82)),
    )
    layers = [[["field", 180 * 180]]] * 21
    tile = 100 * 180 + 100
    layers[10] = [["field", tile], ["cabin_north", 1], ["field", 180 * 180 - tile - 1]]
    if forest:
        layers[10][-1:] = [["field", 10], ["forest", 1], ["field", 14288]]
        east_road(world, 111)
    else:
        submap(world)
    write(world / "o.0.0", dict(layers=layers, npcs=[hunter]))


def doctor(world):
    """Only the first of the doctor's two files belongs to mission 7."""
    native_job(
        world,
        2404,
        "GET_SOFTWARE",
        profession="NC_DOCTOR",
        next_uid=51,
        files=(item("software_medical", mission_id=7), item("software_blood_data")),
        item_id="software_medical",
        follow_up="MISSION_GET_ZOMBIE_BLOOD_ANAL",
    )
    submap(world)


def saved_lesson(world, *, paused=False, recovery=False, slow=False, reapply=False):
    """Speech class and an unrelated active job, both with the same teacher."""
    if reapply:
        paused = True
    lesson = dict(
        type="ACT_TRAIN",
        actor=None,
        position=0,
        index=6,
        name="speech",
        moves_total=8500,
        moves_left=21 if paused and not reapply else 47 if recovery else 6681,
        values=[1],
    )
    speech = dict(level=1, exercise=73)
    if recovery:
        speech["highestlevel"] = 2
    student = dict(skills=dict(speech=speech))
    if slow:
        # The native save's speed_bonus is temporary. Load the base once
        # and let the game recompute temporary modifiers during play.
        student.update(speed=80, speed_bonus=19, int_max=6)
        student["skills"]["melee"] = dict(level=3)
    classroom(world, student, lesson, paused=paused, private=reapply)


def book_practice(world, *, disabled=False):
    """A carried manual, no native activity, and one point to promotion."""
    character(
        world / "test.sav",
        (2405, 2405, 0),
        turn=43_200,
        speed=100,
        focus_pool=100,
        worn=[item("backpack")],
        inv=[item("wizard_beginner")],
        magic=dict(mana=613, spellbook=[dict(id="magic_missile", xp=4880)]),
        skills=dict(spellcraft=dict(level=0, istraining=not disabled)),
    )
    overmap(world)
    submap(world, terrain=[["t_grass", 144]])


def spell_drill(world, *, promotion=False, dark=False, disabled=False, capped=False):
    """Spell XP is already in the BN book. Skill exercise is still due."""
    xp, left, counts = 282, 100, [282, 0, 0, 1799, 190]
    if promotion:
        xp, left, counts = 4880, 1_000_000, [19, 0, 0, 214]
    elif capped:
        xp, left, counts = 173_968, 56, [381, 1, 0, 2168, 319]
    elif dark:
        xp, left, counts = 4531, 160_000, [31, 0, 0, 200]
    character(
        world / "test.sav",
        (2405, 2405, 0),
        turn=86_417 if dark else 43_200,
        speed=83 if capped else 100,
        focus_pool=100,
        magic=dict(mana=613, spellbook=[dict(id="magic_missile", xp=xp)]),
        skills=dict(
            spellcraft=dict(
                level=2 if capped else 0,
                exercise=15 if capped else 0,
                istraining=not disabled,
            )
        ),
        activity=dict(
            type="ACT_STUDY_SPELL",
            actor=None,
            index=-1,
            position=-(2**31),
            targets=[],
            auto_resume=False,
            name="magic_missile",
            moves_total=10_100 if promotion else 180_000,
            moves_left=left,
            str_values=["gain_level" if promotion else "", "study"],
            values=counts,
        ),
    )
    overmap(world)
    submap(world, terrain=[["t_floor" if dark else "t_grass", 144]])


def spell_reading(world, *, lamp=None, implant=False):
    """Restore only the last tick of a non-suspendable spellbook activity."""
    night = bool(lamp or implant)
    student = dict(
        speed=100 if night else 83,
        magic=dict(mana=613, spellbook=[]),
        activity=dict(
            type="ACT_STUDY_SPELL",
            actor=None,
            index=-1,
            position=-(2**31),
            targets=[],
            auto_resume=False,
            name="magic_missile",
            moves_total=360_000,
            moves_left=100 if night else 29,
            str_values=["", "learn"],
            values=[0, 0, 0, 3599 if night else 4337],
        ),
    )
    if lamp:
        student.update(worn=[item("backpack")], inv=[item(lamp)])
    if implant:
        student.update(
            my_bionics=[dict(id="bio_flashlight"), dict(id="bio_power_storage")],
            power_level="12 kJ",
            max_power_level="100 kJ",
        )
    character(
        world / "test.sav", (2405, 2405, 0), turn=86_417 if night else 43_200, **student
    )
    overmap(world)
    submap(world, terrain=[["t_floor" if night else "t_grass", 144]])


def spell_lesson(world, *, practice=False, enroll=False):
    """Start at the last turn, pause a known spell, or request a full lesson."""
    book = [dict(id="magic_missile", xp=6632)] if practice else []
    student = dict(magic=dict(mana=613, spellbook=book))
    if practice:
        student["mutations"] = {"MAGUS": {}}
    lesson = None
    if not enroll:
        lesson = dict(
            type="ACT_TRAIN",
            actor=None,
            position=0,
            index=6,
            name="magic_missile",
            moves_total=360_000 if practice else 720_000,
            moves_left=30_021 if practice else 21,
            values=[3 if practice else 1],
        )
    classroom(world, student, lesson, paused=practice, private=True)


def classroom(world, student, lesson, *, paused, private):
    """The instructor also owns a medical job that should survive the class."""
    character(
        world / "test.sav",
        turn=43200,
        active_mission=2,
        active_missions=[2],
        focus_pool=31,
        **student,
        worn=[item("jacket_leather")],
        inv=[item("vacutainer"), item("usb_drive")],
        activity={"type": "ACT_NULL"} if paused or lesson is None else lesson,
        backlog=[lesson] if paused else [],
    )
    job = dict(
        uid=2,
        type_id="MISSION_GET_ANTIBIOTICS",
        npc_id=6,
        player_id=1,
        status="in_progress",
        deadline=43_200 + 86_400,
    )
    write(world / "master.gsav", dict(next_mission_id=5, active_missions=[job]))
    teacher = dict(
        id=6,
        name="Teacher",
        abs_pos=[2400, 2401, 0],
        my_fac="no_faction",
        myclass="NC_DOCTOR",
        attitude=1,
        str_max=9,
        skills=dict(speech=dict(level=5)),
        op_of_u=dict(owed=5000),
        chatbin=dict(
            first_topic="TALK_REFUGEE_Uyen_1" if private else "TALK_NPC_EVAC_SURVIVOR",
            missions_assigned=[2],
            mission_selected=2,
        ),
        inv=[],
        body=dict(torso=dict(hp_cur=83, hp_max=87)),
    )
    if "magic" in student:
        teacher["magic"] = dict(mana=0, spellbook=[dict(id="magic_missile", xp=13723)])
    overmap(world, npcs=[teacher])
    submap(world)


def farm_lesson(world, *, martial=False):
    """One step onto a farm satisfies two different BN travel predicates."""
    student = {}
    if martial:
        student.update(
            martial_arts_data=dict(
                ma_styles=["style_none", "style_kicks", "style_judo"],
                style_selected="style_judo",
            ),
            skills=dict(
                melee=dict(level=0, exercise=27), unarmed=dict(level=0, exercise=61)
            ),
            worn=[item("backpack")],
            inv=[item("manual_karate")],
        )
    character(
        world / "test.sav",
        turn=43200,
        active_mission=3,
        active_missions=[2, 3],
        **student,
    )
    jobs = dict(npc_id=2, player_id=1, status="in_progress", deadline=0)
    farm = dict(jobs, uid=3, type_id="MISSION_REACH_FARM_HOUSE", value=60000)
    dairy = dict(
        jobs,
        uid=2,
        type_id="MISSION_ISHERWOOD_BARRY_1",
        value=20000,
        target=[98, 100, 0],
    )
    write(world / "master.gsav", dict(next_mission_id=4, active_missions=[farm, dairy]))
    guide = dict(
        id=2,
        name="Guide",
        abs_pos=[2400, 2401, 0],
        my_fac="no_faction",
        myclass="NC_DOCTOR",
        attitude=1,
        str_max=9,
        skills={"firstaid": {"level": 12}, "speech": {"level": 5}},
        chatbin=dict(
            first_topic="TALK_NPC_EVAC_SURVIVOR",
            missions_assigned=[2, 3],
            mission_selected=3,
        ),
        inv=[],
        body=dict(torso=dict(hp_cur=83, hp_max=87)),
    )
    if martial:
        guide["martial_arts_data"] = dict(
            ma_styles=[
                "style_none",
                "style_kicks",
                "style_wingchun",
                "style_judo",
                "style_karate",
                "style_aikido",
            ],
            style_selected="style_karate",
        )
    layers = [[["field", 180 * 180]]] * 21
    start = 100 * 180 + 98
    layers[10] = [
        ["field", start],
        ["dairy_farm_isherwood_W_north", 1],
        ["farm_2_west", 1],
        ["field", 180 * 180 - start - 2],
    ]
    write(world / "o.0.0", dict(layers=layers, npcs=[guide]))
    submap(world, 200)
    submap(world, 199)
    submap(world, 197)


def empty_pockets(world):
    """Start next to a doctor with a blood test offer and no storage."""
    character(world / "test.sav", (2404, 2400, 0), turn=43200, worn=[], inv=[])
    job = dict(
        uid=7,
        type_id="MISSION_GET_ZOMBIE_BLOOD_ANAL",
        item_id="software_blood_data",
        item_count=1,
        npc_id=2,
        player_id=-1,
        status="yet_to_start",
        deadline=0,
    )
    write(world / "master.gsav", dict(next_mission_id=8, active_missions=[job]))
    neighbor(world, 2404, "NC_DOCTOR", missions=[7])
    submap(world)


def workstation(world, *, across_border=False):
    """An unlocked, position-bearing console stores a single assigned download."""
    start = 2339 if across_border else 2404
    native_job(
        world, start, "GET_SOFTWARE", step=0, item_id="software_useless", value=80000
    )
    if across_border:
        # The imported square ends at x=2399. Cover the path from the
        # giver at x=2338 to the border with six consecutive submaps.
        for x in range(97, 100):
            halves = [
                dict(
                    version=30,
                    coordinates=[x * 2 + dx, 200, 0],
                    terrain=[["t_floor", 144]],
                )
                for dx in (0, 1)
            ]
            map_tile(world, x, 100, 0, halves)
    column = 1 if across_border else 5
    terminal = dict(
        name="Workstation",
        security=0,
        mission=7,
        options=[
            dict(name="Download Software", action="download_software", security=0)
        ],
    )
    submap(
        world,
        terrain=[["t_floor", column], "t_console", ["t_floor", 143 - column]],
        computers=[[column, 0], terminal],
    )


def missions(world, badge):
    """Link avatar history, NPC assignments and master records using BN mission ids."""

    def job(uid, name, status="in_progress", deadline=0):
        return dict(
            uid=uid,
            type_id="MISSION_" + name,
            status=status,
            npc_id=2,
            player_id=-1 if status == "yet_to_start" else 1,
            deadline=deadline,
        )

    # A timed mission without a deadline is imported as history only.
    jobs = [job(2, "GET_ANTIBIOTICS", deadline=4_002_126)]
    assigned = [2]
    extra = {}
    if badge:
        assigned.append(3)
        jobs.extend(
            [
                job(1, "LEARN_ABOUT_CATTAIL_JELLY", "yet_to_start"),
                job(3, "GET_DEPUTY_BADGE"),
                job(4, "GET_BLACK_BOX", "success"),
                job(5, "EVAC_SMOKER_GET_CIGARETTES", "failure"),
            ]
        )
        extra = dict(
            completed_missions=[4],
            failed_missions=[5],
            worn=[item("backpack")],
            inv=[item("badge_deputy")],
        )
    character(
        world / CHARACTER,
        active_mission=2,
        active_missions=assigned,
        monsters=[] if badge else [zombie()],
        **extra,
    )
    submap(world, vehicles=[] if badge else [bicycle()])
    write(world / "master.gsav", dict(active_missions=jobs))
    chat = dict(
        first_topic="TALK_NPC_EVAC_SURVIVOR",
        missions_assigned=assigned,
        missions=[1] if badge else [],
        mission_selected=assigned[-1],
    )
    resident = dict(
        id=2,
        name="Neighbor",
        abs_pos=[2401, 2400, 0],
        my_fac="no_faction",
        myclass="NC_SCAVENGER",
        attitude=1,
        str_max=9,
        inv=[],
        chatbin=chat,
        body=dict(torso=dict(hp_cur=83, hp_max=87)),
        op_of_u=dict(owed=4830),
    )
    overmap(world, npcs=[resident])


def batteries(*banks):
    furniture, active = [], []
    for x, y, charge in banks:
        furniture.append([x, y, "f_battery"])
        active.extend([[x, y], ["battery", dict(stored=charge, max_stored=10000)]])
    return dict(furniture=furniture, active_furniture=active)


def fitted_clothes(world):
    """Two copies on connected floors and a third item worn by the guard."""
    character(world / "test.sav", turn=43200)
    guard = dict(
        id=2,
        name="Taylor",
        abs_pos=[2402, 2400, 0],
        my_fac="no_faction",
        myclass="NC_SCAVENGER",
        attitude=1,
        str_max=8,
        chatbin=dict(first_topic="TALK_NPC_EVAC_SURVIVOR"),
        body=dict(torso=dict(hp_cur=83, hp_max=87)),
        worn=[item("pants_cargo", item_tags=["FIT"])],
        inv=[],
    )
    overmap(world, npcs=[guard])
    for z, stairs, size in [
        (0, "t_stairs_down", "OVERSIZE"),
        (-1, "t_stairs_up", "UNDERSIZE"),
    ]:
        submap(
            world,
            z=z,
            terrain=[stairs, ["t_floor", 143]],
            items=[1, 0, [item("hoodie", item_tags=["FIT", size])]],
        )


def buildings(root):
    station = root / "station"
    character(station / CHARACTER, (2405, 2405, 0))
    fields = [6, 3, ["fd_fire", 2, -13, "fd_smoke", 1, 15]]
    for y in range(3, 7):
        fields.extend([8, y, ["fd_smoke", 1, 0]])
    submap(station, **batteries((1, 1, 734)), fields=fields)

    for name in ["stairs", "circuit"]:
        world = root / name
        character(world / CHARACTER)
        submap(
            world,
            terrain=["t_stairs_down", ["t_floor", 143]],
            furniture=[[1, 0, "f_recharge_station"]],
        )
        submap(
            world,
            z=-1,
            terrain=["t_floor", "t_stairs_up", ["t_floor", 142]],
            temperature=-18,
            **batteries((3, 0, 133)),
        )

    # Connections are relative offsets and must exist in both directions.
    circuit = root / "circuit"
    submap(circuit, x=199, **batteries((10, 2, 211), (11, 1, 734)))
    submap(circuit, y=199, **batteries((2, 9, 517)))
    overmap(
        circuit,
        electric_grid_connections=[
            [[100, 100, 0], [-1, 0, 0], [0, 0, -1]],
            [[99, 100, 0], [1, 0, 0]],
            [[100, 100, -1], [0, 0, 1]],
        ],
    )


def supplies(root):
    world = root / "radiation"
    character(
        world / CHARACTER,
        radiation=37,
        worn=[item("backpack")],
        my_bionics=[dict(id="bio_power_storage"), dict(id="bio_geiger")],
        power_level="2 kJ",
        max_power_level="100 kJ",
        inv=[
            item("geiger_off"),
            item("light_battery_cell", item("battery", charges=2)),
        ],
    )
    submap(world, radiation=[88, 1, 0, 143])

    world = root / "wounds"
    character(
        world / CHARACTER,
        monsters=[zombie()],
        effects={
            "bleed": {
                "4": dict(eff_type="bleed", bp="arm_l", intensity=2, duration=123)
            },
            "downed": {
                "12": dict(eff_type="downed", bp="num_bp", intensity=1, duration=2)
            },
        },
    )
    submap(world, vehicles=[bicycle()])

    world = root / "pantry"
    # Four objects on the floor precede the worn gear, bat and food.
    # The sealed jar and its milk therefore become instances 11 and 12.
    submap(
        world,
        items=[
            4,
            4,
            [item(name) for name in ("hammer", "rock", "wrench", "screwdriver")],
        ],
    )
    character(
        world / CHARACTER,
        worn=[item("jacket_leather"), item("backpack")],
        weapon=item("bat"),
        inv=[
            item("apple", charges=1, rot=579600),
            item("bottle_plastic", item("milk", charges=2, rot=79200)),
            item("jar_glass_sealed", item("milk", charges=2, rot=25200)),
        ],
    )


def taming(world):
    """Tame a wild horse, transfer real tack, dismount and saddle it again."""
    character(
        world / "test.sav",
        turn=43200,
        skills={"survival": 1},
        monsters=[dict(typeid="mon_horse", hp=90, friendly=0, pos_abs=[2401, 2400, 0])],
        worn=[item("backpack")],
        inv=[item("cattlefodder"), item("horse_tack")],
    )
    submap(world)


def mounted_floors(dest):
    """Dogs can use stairs, a flying bee can use a ladder, and horses need a rider to dismount."""
    for name, kind, ladder in [
        ("mount_stairs", "mon_dog", False),
        ("mount_push", "mon_dog", False),
        ("mount_aligned", "mon_dog", False),
        ("mount_ladder", "mon_bee", True),
        ("mount_horse_block", "mon_horse", False),
        ("mount_dog_block", "mon_dog", True),
    ]:
        world = dest / name
        origin = (2405, 2405, 0)
        mount = dict(
            typeid=kind,
            unique_name="Pip",
            hp=20,
            friendly=-1,
            pos_abs=origin,
            mounted_player_id=1,
            effects=dict(
                pet=effect("pet", 1),
                ridden=effect("ridden", 1),
                monster_saddled=effect("monster_saddled", 1),
            ),
            tack_item=item("horse_tack"),
        )
        monsters = [mount]
        if name in {"mount_push", "mount_aligned"}:
            mount["speed"] = 150
            x = 2406 if name == "mount_push" else 2405
            monsters.append(
                dict(typeid="mon_zombie", hp=10, speed=1, pos_abs=(x, 2405, 1))
            )
        character(
            world / "test.sav",
            origin,
            monsters,
            turn=43200,
            skills={"survival": 4},
            mutations={"SMALL2": {}},
            mounted_creature=0,
            effects={"riding": effect("riding", 1)},
        )
        if name == "mount_push":
            submap(world, terrain=[["t_floor", 65], "t_stairs_up", ["t_floor", 78]])
            submap(
                world, z=1, terrain=[["t_floor", 66], "t_stairs_down", ["t_floor", 77]]
            )
        elif ladder:
            for z, tile in enumerate(["t_ladder_up", "t_ladder_down"]):
                submap(world, z=z, terrain=[["t_floor", 65], tile, ["t_floor", 78]])
        else:
            dog_floors(world)


def companions(dest):
    """Independent pens, cockpits and mount-targeted attacks for reproducible saves."""
    origin = (2405, 2405, 0)
    east = (2406, 2405, 0)
    for name in (
        "milk",
        "milk_drink",
        "milk_pour",
        "milk_spill",
        "shear",
        "mech",
        "mech_burst",
        "mech_charge",
        "mech_wall",
        "mech_collision",
        "horse_melee",
        "horse_acid",
        "horse_sap",
        "horse_bile",
        "mech_card",
        "bot_card",
        "grocery_pay",
        "grocery_expire",
        "bot_off",
        "bot_reload",
        "bot_deploy",
        "bot_drone",
        "bot_hauler",
    ):
        world = dest / name
        actor = dict(worn=[item("backpack")])
        pet = dict(
            typeid="mon_sheep",
            pos_abs=east,
            hp=90,
            friendly=-1,
            effects={"pet": effect("pet", 1)},
        )
        actors = [pet]
        if name.startswith("milk") or name == "shear":
            pet.update(unique_name="Juniper", ammo={"milk_raw": 5}, udder_timer=43200)
            actor["inv"] = [
                item("bottle_plastic"),
                item("bottle_plastic"),
                item("elec_shears", id=27, charges=75),
            ]
            if name.startswith("milk_"):
                actor["inv"] = []
            if name == "shear":
                pet["effects"]["tied"] = effect("tied", 1)
                actor["activity"] = dict(
                    type="ACT_SHEAR",
                    moves_total=60000,
                    moves_left=1500,
                    coords=[east],
                    targets=[27],
                    str_values=["temp_tie"],
                )
        elif name in ("mech_card", "bot_card"):
            # Idle robots have BN friendly 0 and no pet effect. The
            # cleaner bot takes the industrial card. The hauler south of
            # the survivor needs a military card that is not carried.
            pet.update(typeid="mon_mech_lifter", hp=400)
            del pet["friendly"], pet["effects"]
            actor["inv"] = [item("id_industrial"), item("id_industrial")]
            if name == "mech_card":
                actor["inv"].append(
                    item("huge_atomic_battery_cell", item("battery", charges=90001))
                )
            else:
                pet.update(typeid="mon_hazmatbot", hp=120)
                actors.append(
                    dict(typeid="mon_haulerbot", hp=120, pos_abs=(2405, 2406, 0))
                )
        elif name == "grocery_pay":
            # A neutral grocery bot sells friendship for 10 cents a minute.
            # The two cash cards hold $12.34 and $5.00.
            pet.update(typeid="mon_grocerybot", hp=80)
            del pet["friendly"], pet["effects"]
            actor["inv"] = [item("cash_card", charges=1234), item("cash_card", charges=500)]
        elif name == "grocery_expire":
            # 30 paid seconds are left of a ten-minute friendship. The bag
            # holds a hammer and a rock that drop on expiry.
            pet.update(
                typeid="mon_grocerybot",
                hp=80,
                storage_item=item("backpack"),
                inv=[item("hammer"), item("rock")],
            )
            pet["effects"]["pet"] = effect("pet", 600)
            pet["effects"]["paid"] = effect("paid", 30)
            pet["special_attacks"] = {"PAID_BOT": {"cooldown": 0, "enabled": True}}
            actor["inv"] = [item("cash_card", charges=300)]
        elif name == "bot_off":
            # A friendly light turret east keeps 90 rounds in its BN ammo
            # map. The pet cleaner bot south carries a backpack with a rock
            # and a leash. Both deactivate into their items.
            pet.update(typeid="mon_turret_light", hp=30, ammo={"9mmfmj": 90})
            del pet["effects"]
            actors.append(
                dict(
                    typeid="mon_hazmatbot",
                    hp=120,
                    pos_abs=(2405, 2406, 0),
                    friendly=-1,
                    unique_name="Bolt",
                    effects={"pet": effect("pet", 1), "leashed": effect("leashed", 1)},
                    storage_item=item("backpack"),
                    inv=[item("rock")],
                    tied_item=item("rope_6"),
                )
            )
        elif name == "bot_deploy":
            # Shutdown leaves the turret and 90 rounds east. The western
            # wall makes a free refusal possible before reactivating it.
            pet.update(typeid="mon_turret_light", hp=15, ammo={"9mmfmj": 90})
            del pet["effects"]
            actor.update(
                skills={"electronics": 6, "computer": 6},
                inv=[item("9mmfmj", charges=80)],
            )
        elif name == "bot_drone":
            actors = []
            actor.update(
                skills={"electronics": 6, "computer": 6},
                inv=[item("bot_grenade_hack")],
            )
        elif name == "bot_hauler":
            pet.update(typeid="mon_haulerbot", hp=120, unique_name="Bolt")
        elif name == "bot_reload":
            # A friendly light turret east holds 40 of its 90 rounds. The
            # survivor carries 80 loose rounds of the same ammo.
            pet.update(typeid="mon_turret_light", hp=30, ammo={"9mmfmj": 40})
            del pet["effects"]
            actor["inv"] = [item("9mmfmj", charges=80)]
        elif name in ("mech_charge", "mech_wall", "mech_collision"):
            charge = name == "mech_charge"
            cell = item(
                "huge_atomic_battery_cell",
                item("battery", charges=99701 if charge else 70005),
                item_vars={"last_relic_process": "43200"},
            )
            pet.update(
                typeid="mon_mech_lifter",
                hp=400,
                battery_item=cell,
                pos_abs=origin,
                mounted_player_id=1,
            )
            pet["effects"]["ridden"] = effect("ridden", 1)
            actor.update(mounted_creature=0, effects={"riding": effect("riding", 1)})
            if not charge:
                for dx in range(1, 3 if name == "mech_collision" else 2):
                    actors.append(
                        dict(
                            typeid="mon_zombie_hulk",
                            hp=480,
                            pos_abs=(origin[0] + dx, origin[1], 0),
                            speed=1,
                            moves=0,
                        )
                    )
        elif name.startswith("mech"):
            burst = name == "mech_burst"
            pet.update(
                typeid="mon_mech_combat" if burst else "mon_mech_recon",
                hp=550 if burst else 320,
            )
            actor["inv"] = [
                item(
                    "huge_atomic_battery_cell",
                    item("battery", charges=149 if burst else 90001),
                )
            ]
        else:
            acid = name == "horse_acid"
            pet.update(
                typeid="mon_horse",
                unique_name="Willow",
                pos_abs=origin,
                mounted_player_id=1,
                training_level=1,
            )
            pet["effects"]["ridden"] = effect("ridden", 1)
            actor.update(
                mounted_creature=0,
                effects={"riding": effect("riding", 1)},
                skills={"survival": 4},
            )
            # A mounted wait lasts 34 moves. At speed 3 each attacker
            # earns the final move for its shot on the intended wait.
            distance = 3 if acid else 1
            offsets = [(distance, 0), (0, distance)]
            if name in ("horse_sap", "horse_bile"):
                sap = name == "horse_sap"
                attack = "SPIT_SAP" if sap else "BOOMER"
                # At seed 42 the sap passes the first hulk and hits the
                # one beside the horse. Bile sprays past an occupied tile.
                for dx in [1, 2] if sap else [2]:
                    actors.append(
                        dict(
                            typeid="mon_zombie_hulk",
                            pos_abs=(origin[0] + dx, origin[1], 0),
                            hp=480,
                            speed=1,
                        )
                    )
                actors.append(
                    dict(
                        typeid="mon_biollante" if sap else "mon_boomer",
                        hp=120 if sap else 40,
                        pos_abs=(2408, 2405, 0),
                        anger=30,
                        morale=50,
                        aggro_character=False,
                        speed=3,
                        moves=149 if sap else 249,
                        special_attacks={attack: {"cooldown": 0, "enabled": True}},
                    )
                )
                offsets = []
            for turn, (dx, dy) in enumerate(offsets, 1):
                actors.append(
                    dict(
                        typeid="mon_slug_giant",
                        hp=110,
                        pos_abs=(origin[0] + dx, origin[1] + dy, origin[2]),
                        anger=30,
                        morale=50,
                        aggro_character=False,
                        speed=3,
                        moves=(300 if acid else 100) - turn,
                        special_attacks={"ACID": {"cooldown": 0, "enabled": acid}},
                    )
                )
        character(
            world / "test.sav",
            origin,
            actors,
            turn=43919 if name == "mech_charge" else 43200,
            **actor,
        )
        # A roofed floor leaves a slug or a robot with only one square of
        # night vision. A robot on grass can follow the survivor at noon.
        grass = name in (
            "horse_acid",
            "horse_sap",
            "horse_bile",
            "bot_card",
            "grocery_pay",
            "grocery_expire",
        )
        terrain = [["t_grass" if grass else "t_floor", 144]]
        if name == "mech_wall":
            terrain = [["t_floor", 67], "t_wall_bulkhead", ["t_floor", 76]]
        elif name == "bot_deploy":
            terrain = [["t_floor", 64], "t_wall", ["t_floor", 79]]
        elif name == "bot_drone":
            # The drone chooses the only available neighbor, due east.
            terrain = [["t_wall", 65], ["t_floor", 2], ["t_wall", 77]]
        submap(world, terrain=terrain)


def turrets(dest):
    """Keep the shooter, target and survivor close enough to see each other."""
    for name, offset, target in (
        ("turret_friend", 1, 3),
        ("turret_hostile", 2, None),
        ("turret_screen", 1, -2),
    ):
        world = dest / name
        friendly = target is not None
        actors = [
            dict(
                typeid="mon_turret_light",
                pos_abs=(2405 + offset, 2405, 0),
                friendly=-1 if friendly else 0,
                hp=30,
                ammo={"9mmfmj": 90 if friendly else 1},
                special_attacks={"gun": dict(enabled=True, cooldown=0)},
            )
        ]
        if friendly:
            actors.append(
                dict(
                    typeid="mon_zombie_hulk",
                    pos_abs=(2405 + target, 2405, 0),
                    hp=480,
                    effects={"stunned": effect("stunned", 60)},
                )
            )
        character(world / "test.sav", (2405, 2405, 0), actors, turn=43200, worn=[])
        submap(world, terrain=[["t_grass", 144]])


def pulses(dest):
    """Aim one square north of the survivor, clear of the damaged turret."""
    for name, tool in (
        ("pulse_emp", "grenade_emp"),
        ("pulse_scramble", "scrambler"),
        ("pulse_expiry", None),
    ):
        world = dest / name
        turret = dict(
            typeid="mon_turret_light",
            pos_abs=(2406, 2405, 0),
            friendly=0 if tool else 2,
            hp=15,
            ammo={"9mmfmj": 17 if tool else 1},
            special_attacks={"gun": dict(enabled=tool is None, cooldown=0)},
        )
        character(
            world / "test.sav",
            (2405, 2405, 0),
            [turret],
            turn=43200,
            worn=[item("jacket_leather")],
            inv=[item(tool)] if tool else [],
            my_bionics=[dict(id="bio_power_storage")],
            power_level="50 kJ",
            max_power_level="100 kJ",
        )
        submap(world, terrain=[["t_grass", 144]])


def death_effects(dest):
    """Strike a damaged enemy on the eastern square and inspect its remains."""
    for name, kind in (
        ("wreck_magazines", "mon_secubot"),
        ("acid_remains", "mon_zombie_acidic"),
        ("smoke_burst", "mon_zombie_smoker"),
    ):
        world = dest / name
        enemy = dict(
            typeid=kind,
            hp=1,
            pos_abs=(2406, 2405, 0),
            anger=100,
            morale=100,
            aggro_character=True,
            effects={"stunned": effect("stunned", 60)},
        )
        if name == "wreck_magazines":
            enemy["ammo"] = {"556": 61}
        character(
            world / "test.sav",
            (2405, 2405, 0),
            [enemy],
            turn=43200,
            worn=[item("backpack")],
            weapon=item("hammer_sledge"),
            skills={"melee": 7, "bashing": 7},
            stamina=10000,
        )
        submap(world, terrain=[["t_grass", 144]])


def death_spawns(dest):
    """A single cut reveals a brood, a second generation or a shared truce.

    A step only changes places with an ally, so the truce ends in a reach
    attack. That needs a long weapon.
    """
    for name, kind in (
        ("split_worm", "mon_worm"),
        ("split_blob", "mon_blob_large"),
        ("split_truce", "mon_blob"),
        ("roach_nest", "mon_pregnant_giant_cockroach"),
    ):
        world = dest / name
        parent = dict(
            typeid=kind,
            hp=1,
            pos_abs=(2406, 2405, 0),
            friendly=9 if name == "split_truce" else 0,
            effects={"stunned": effect("stunned", 60)},
            no_extra_death_drops=True,
        )
        character(
            world / "test.sav",
            (2405, 2405, 0),
            [parent],
            turn=43200,
            worn=[item("backpack")],
            weapon=item("naginata" if name == "split_truce" else "katana"),
            skills={"melee": 7, "cutting": 7},
            stamina=10000,
        )
        submap(world, terrain=[["t_grass", 144]])


def death_bursts(dest):
    """Kill a robot or a fuel carrier, or watch a zombie burn beside the survivor."""

    def target(kind, x, y=2405, hp=1, **effects):
        effects["stunned"] = effect("stunned", 60)
        return dict(
            typeid=kind,
            hp=hp,
            pos_abs=(x, y, 0),
            effects=effects,
            no_extra_death_drops=True,
        )

    lit = effect("onfire", 4)
    for name, actors, walls in (
        # The first blast kills the second robot, whose own blast reaches the
        # last zombie. Armor stops 11 of the 60 points on the soldier twice.
        (
            "blast_chain",
            [
                target("mon_hazmatbot", 2406),
                target("mon_zombie_soldier", 2407, hp=100),
                target("mon_hazmatbot", 2408, hp=5),
                target("mon_zombie", 2411, hp=80),
            ],
            (),
        ),
        # Only a tank breaks the wall in front of the northern zombie.
        (
            "blast_wall",
            [
                target("mon_uafv_xm246e1", 2406),
                target("mon_zombie", 2406, 2403, hp=80),
            ],
            [(6, 4)],
        ),
        ("fuel_spark", [target("mon_gas_zombie", 2406)], ()),
        ("fuel_fire", [target("mon_gas_zombie", 2406, onfire=lit)], ()),
        ("burning_zombie", [target("mon_zombie", 2407, hp=80, onfire=lit)], ()),
        # The bile reaches the first zombie but not the second.
        (
            "bile_burst",
            [
                target("mon_boomer_huge", 2406),
                target("mon_zombie", 2406, 2404, hp=80),
                target("mon_zombie", 2408, hp=80),
            ],
            (),
        ),
    ):
        world = dest / name
        character(
            world / "test.sav",
            (2405, 2405, 0),
            actors,
            turn=43200,
            worn=[item("backpack")],
            weapon=item("nodachi"),
            skills={"melee": 10, "cutting": 10},
            stamina=10000,
        )
        terrain = [["t_dirt", 1] for _ in range(144)]
        for x, y in walls:
            terrain[12 * y + x] = ["t_wall", 1]
        submap(world, terrain=terrain)


def wave_rules(dest):
    """One world for each rule that only started or imported in wave 1 or later."""
    noon = 43200

    # The vines hold the zombie and hurt it only once.
    world = dest / "spell_vines"
    character(
        world / "test.sav",
        (2405, 2405, 0),
        [
            dict(
                typeid="mon_zombie",
                pos_abs=(2408, 2405, 0),
                hp=80,
                effects={"stunned": effect("stunned", 60)},
            )
        ],
        turn=noon,
        int_max=16,
        magic=dict(mana=900, spellbook=[dict(id="druid_veggrasp", xp=0)]),
        skills={"spellcraft": 10},
        stamina=10000,
    )
    submap(world, terrain=[["t_grass", 144]])

    # A gas that earlier releases leave out of the import.
    world = dest / "strange_gas"
    character(world / "test.sav", (2405, 2405, 0), turn=noon, stamina=10000)
    submap(world, terrain=[["t_grass", 144]], fields=[5, 5, ["fd_relax_gas", 3, 0]])

    # The second day of winter brings a snowstorm at seed 42.
    world = dest / "snow_day"
    character(world / "test.sav", (2405, 2405, 0), turn=91 * 86400 + noon)
    submap(world, terrain=[["t_grass", 144]])


def mounted_combat(dest):
    """Face one adjacent enemy with the same rider stats, in and out of the saddle."""
    for name in ["mount_strike", "mount_guard", "foot_guard"]:
        world = dest / name
        origin = (2405, 2405, 0)
        strike = name == "mount_strike"
        enemy = dict(
            typeid="mon_zombie" if strike else "mon_zombie_armored",
            hp=80 if strike else 120,
            speed=1 if strike else 100,
            pos_abs=(2406, 2405, 0),
            anger=100,
            morale=100,
            aggro_character=True,
        )
        actor = dict(
            skills={"survival": 4, "dodge": 6, "melee": 7, "bashing": 7},
            weapon=item("bat"),
            stamina=10000,
        )
        monsters = [enemy]
        if name != "foot_guard":
            horse = dict(
                typeid="mon_horse",
                unique_name="Willow",
                hp=90,
                speed=100,
                friendly=-1,
                pos_abs=origin,
                mounted_player_id=1,
                training_level=int(not strike),
                effects=dict(
                    pet=effect("pet", 1),
                    ridden=effect("ridden", 1),
                    monster_saddled=effect("monster_saddled", 1),
                ),
                tack_item=item("horse_tack"),
            )
            monsters.insert(0, horse)
            actor.update(mounted_creature=0, effects={"riding": effect("riding", 1)})
        character(world / "test.sav", origin, monsters, turn=43200, **actor)
        submap(world)


def mounted_threats(dest):
    """The same enemy faces an ordinary horse, a combat mount and a bareback rider."""
    for name in ["mount_refusal", "mount_trained", "mount_spooked"]:
        world = dest / name
        origin = (2405, 2405, 0)
        horse = dict(
            typeid="mon_horse",
            unique_name="Willow",
            hp=90,
            friendly=-1,
            pos_abs=origin,
            mounted_player_id=1,
            effects=dict(pet=effect("pet", 1), ridden=effect("ridden", 1)),
        )
        if name != "mount_spooked":
            horse["tack_item"] = item("horse_tack")
            horse["effects"]["monster_saddled"] = effect("monster_saddled", 1)
        else:
            # A wait on this slower mount advances exactly one full second.
            horse["speed"] = 100
        if name == "mount_trained":
            horse["training_level"] = 1
        # This slow hostile stays two tiles east while the rider waits.
        enemy = dict(
            typeid="mon_zombie",
            hp=80,
            speed=1,
            pos_abs=(2407, 2405, 0),
            anger=100,
            morale=100,
            aggro_character=True,
        )
        character(
            world / "test.sav",
            origin,
            [horse, enemy],
            turn=43200,
            skills={"survival": 4},
            mounted_creature=0,
            effects={"riding": effect("riding", 1)},
        )
        submap(world)


def mounts(world):
    """Ride a trained horse through a web, break free and dismount."""
    horse = dict(
        typeid="mon_horse",
        hp=90,
        friendly=-1,
        pos_abs=[2401, 2400, 0],
        tack_item=item("horse_tack"),
        effects={
            "monster_saddled": {
                "12": dict(eff_type="monster_saddled", bp=12, duration=1, intensity=1)
            }
        },
    )
    character(world / "test.sav", turn=43200, skills={"survival": 1}, monsters=[horse])
    submap(world, fields=[2, 0, ["fd_web", 3, 0]])


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument(
        "output", type=Path, help="new directory in an existing parent folder"
    )
    dest = parser.parse_args().output
    try:
        if any(parent.is_symlink() for parent in dest.parents):
            parser.error("choose a path without symbolic links")
        dest.mkdir(mode=0o700)
        survivors(dest)
        residents(dest / "residents")
        followup(dest / "followup")
        hunted(dest / "hunt")
        unfinished_hunt(dest / "unfinished_hunt")
        tracker(dest / "tracker")
        tracker(dest / "tracker_road", forest=True)
        horde(dest / "horde")
        animal_jobs(dest)
        stair_dogs(dest)
        leash_dogs(dest)
        pet_pushes(dest)
        pet_orders(dest)
        pet_bags(dest)
        pet_storage(dest)
        pet_stacks(dest)
        pet_stash_activities(dest)
        led_stairs(dest)
        pet_armor(dest)
        pet_meals(dest)
        pet_games(dest)
        pet_lessons(dest)
        pack_jobs(dest)
        city_jobs(dest)
        doctor(dest / "doctor")
        empty_pockets(dest / "empty_pockets")
        saved_lesson(dest / "recover_lesson", recovery=True)
        saved_lesson(dest / "speed_lesson", slow=True)
        saved_lesson(dest / "active_lesson")
        saved_lesson(dest / "paused_lesson", paused=True)
        saved_lesson(dest / "reapply_lesson", reapply=True)
        book_practice(dest / "book_level")
        book_practice(dest / "book_timed", disabled=True)
        spell_drill(dest / "spell_timed")
        spell_drill(dest / "spell_level", promotion=True)
        spell_drill(dest / "spell_unlit", dark=True)
        spell_drill(dest / "spell_capped", capped=True)
        spell_drill(dest / "spell_disabled", promotion=True, disabled=True)
        spell_reading(dest / "spell_reading")
        spell_reading(dest / "spell_lamp", lamp="atomic_lamp")
        spell_reading(dest / "spell_dark", lamp="atomic_lamp_off")
        spell_reading(dest / "spell_implant", implant=True)
        spell_lesson(dest / "spell_lesson")
        spell_lesson(dest / "spell_practice", practice=True)
        spell_lesson(dest / "spell_tuition", enroll=True)
        farm_lesson(dest / "farm_lesson")
        farm_lesson(dest / "style_lesson", martial=True)
        workstation(dest / "workstation")
        workstation(dest / "border", across_border=True)
        missions(dest / "world", False)
        missions(dest / "badge", True)
        buildings(dest)
        fitted_clothes(dest / "fitted")
        supplies(dest)
        traps(dest)
        effects(dest / "effects")
        illness(dest / "illness")
        modifiers(dest / "modifiers")
        midnight_puppies(dest / "puppies")
        fungus(dest / "fungus")
        last_filter(dest / "mask")
        parasites(dest / "parasites")
        symptoms(dest / "symptoms")
        shield(dest / "shield")
        food_truck(dest / "food_truck")
        food_truck(dest / "coolers", second_pair=True)
        double_decker(dest / "double_decker")
        mounts(dest / "mounts")
        companions(dest)
        turrets(dest)
        pulses(dest)
        death_effects(dest)
        death_spawns(dest)
        death_bursts(dest)
        wave_rules(dest)
        mounted_combat(dest)
        mounted_threats(dest)
        mounted_floors(dest)
        taming(dest / "taming")
        transport_border(dest / "horse_border", bike=False)
        transport_border(dest / "bike_border", bike=True)
        cable_bikes(dest / "cables")
        tank_milk(dest / "tank_milk")
        tank_water(dest / "tank_water")
        occupied_bike(dest / "driver", driving=True)
        occupied_bike(dest / "passenger", driving=False)
        airborne(dest / "airborne")
    except OSError as error:
        parser.error(str(error))
    print(f"Created synthetic BN examples in {dest}")


if __name__ == "__main__":
    main()
