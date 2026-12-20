#include "../catch/catch.hpp"
#include "../map_helpers.h"
#include "../options_helpers.h"
#include "../state_helpers.h"
#include "activity_handlers.h"
#include "avatar.h"
#include "avatar_action.h"
#include "cached_options.h"
#include "calendar.h"
#include "cata_utility.h"
#include "coordinates.h"
#include "dialogue.h"
#include "effect.h"
#include "enums.h"
#include "event/kill_tracker.h"
#include "faction.h"
#include "flag.h"
#include "game.h"
#include "game/mission.h"
#include "input.h"
#include "item.h"
#include "itype.h"
#include "iuse.h"
#include "magic/magic.h"
#include "map/field_type.h"
#include "map/map.h"
#include "math/rng_scope.h"
#include "monexamine.h"
#include "monster.h"
#include "monster_plan.h"
#include "mtype.h"
#include "native_saves.h"
#include "npc.h"
#include "npctalk.h"
#include "options.h"
#include "output.h"
#include "overmap/omdata.h"
#include "overmap/overmap.h"
#include "overmap/overmapbuffer.h"
#include "pathfinding.h"
#include "player_activity.h"
#include "type_id.h"
#include "units_angle.h"
#include "utils/path_info.h"
#include "vehicle/vehicle.h"
#include "vehicle/vehicle_part.h"
#include "world.h"


#if defined(CATA_SDL)
#    include <SDL3/SDL_events.h>
#endif

#include <algorithm>
#include <cstdlib>
#include <optional>
#include <string>
#include <utility>
#include <vector>

namespace {

using crt_test::native_saves;

/// Record the real physician's hand-in, follow-up offer, acceptance and completion.
/// Supply the files directly to keep this independent of generated hospitals.
TEST_CASE_METHOD(native_saves, "rusty_twilight_doctor_saves", "[.][crt_native_doctor]") {
    prepare("CRT Doctor");
    auto& who = get_avatar();
    const auto id = get_map().place_npc(
        who.bub_pos() + point_west, string_id<npc_template>("NPC_evac_shelter_survivor"));
    g->load_npcs();
    auto* const doctor = g->find_npc(id);
    REQUIRE(doctor != nullptr);
    doctor->name = "CRT Physician";
    doctor->myclass = npc_class_id("NC_DOCTOR");
    doctor->chatbin.missions.clear();
    doctor->chatbin.missions_assigned.clear();
    // BN's test harness normally suppresses writing generated submaps.
    disable_mapgen = false;
    auto* const software = mission::reserve_new(mission_type_id("MISSION_GET_SOFTWARE"), id);
    REQUIRE(software != nullptr);
    doctor->add_new_mission(software);
    doctor->chatbin.mission_selected = software;
    talk_function::assign_mission(*doctor);
    who.set_active_mission(*software);
    REQUIRE(software->get_item_id() == itype_id("software_medical"));
    REQUIRE(software->get_follow_up() == mission_type_id("MISSION_GET_ZOMBIE_BLOOD_ANAL"));
    auto drive = item::spawn("usb_drive");
    auto file = item::spawn(software->get_item_id());
    file->mission_id = software->get_id();
    drive->put_in(std::move(file));
    who.i_add(std::move(drive));
    auto evidence = item::spawn("usb_drive");
    evidence->put_in(item::spawn("software_blood_data"));
    who.i_add(std::move(evidence));
    REQUIRE(who.has_mission_item(software->get_id()));
    REQUIRE(software->is_complete(id));
    capture("before");

    talk_function::mission_success(*doctor);
    talk_function::clear_mission(*doctor);
    REQUIRE(doctor->chatbin.missions.size() == 1);
    auto* const follow = doctor->chatbin.missions.front();
    REQUIRE(follow != nullptr);
    REQUIRE(follow->mission_id() == software->get_follow_up());
    REQUIRE_FALSE(who.has_mission_item(software->get_id()));
    capture("offered");

    doctor->chatbin.mission_selected = follow;
    talk_function::assign_mission(*doctor);
    who.set_active_mission(*follow);
    REQUIRE(follow->is_complete(id));
    capture("active");
    talk_function::mission_success(*doctor);
    talk_function::clear_mission(*doctor);
    REQUIRE(who.get_completed_missions().size() == 2);
    capture("completed");
}

/// Use --mods=MagicalNights. Run the same paid dialogue effect before and
/// after cancellation, then save both sides of the actual completion tick.
TEST_CASE_METHOD(native_saves, "rusty_twilight_spell_saves", "[.][crt_native_spells]") {
    prepare("CRT Student");
    disable_mapgen = false;
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    who.int_max = 8;
    who.set_int_bonus(0);
    who.set_speed_base(100);
    who.set_speed_bonus(0);
    who.set_speed_mult(0.0f);
    who.set_skill_level(skill_id("melee"), 0);
    who.set_skill_level(skill_id("spellcraft"), 0);
    const auto subject = spell_id("magic_missile");
    REQUIRE(subject.is_valid());
    REQUIRE_FALSE(who.magic->knows_spell(subject));
    const auto id = get_map().place_npc(
        who.bub_pos() + point_south, string_id<npc_template>("NPC_evac_shelter_survivor"));
    g->load_npcs();
    auto* const teacher = g->find_npc(id);
    REQUIRE(teacher != nullptr);
    teacher->name = "CRT Instructor";
    teacher->myclass = npc_class_id("NC_DOCTOR");
    teacher->set_fac(faction_id("no_faction"));
    teacher->op_of_u.owed = 50000;
    teacher->magic->learn_spell(subject, *teacher, true);
    teacher->magic->get_spell(subject).set_level(5);

    // Keep a real unfinished assignment and its supplies through both lessons.
    auto& chat = teacher->chatbin;
    chat.missions.clear();
    chat.missions_assigned.clear();
    auto* const job = mission::reserve_new(mission_type_id("MISSION_GET_ZOMBIE_BLOOD_ANAL"), id);
    REQUIRE(job != nullptr);
    teacher->add_new_mission(job);
    chat.mission_selected = job;
    talk_function::assign_mission(*teacher);
    who.set_active_mission(*job);
    REQUIRE_FALSE(job->is_complete(who.getID()));
    chat.skill = skill_id("none");
    chat.style = matype_id("");
    chat.dialogue_spell = subject;
    const auto study = [&](const auto seconds) -> void {
        for (auto i = 0; i < seconds; ++i) {
            who.moves = who.get_speed();
            who.activity->do_turn(who);
            calendar::turn += 1_turns;
        }
    };
    capture("spell_before");
    for (const auto known : {false, true}) {
        const auto prefix = std::string(known ? "known_" : "new_");
        const auto seconds = known ? 3600 : 7200;
        const auto cost = known ? 500 : 1000;
        const auto credit = teacher->op_of_u.owed;
        talk_function::start_training(*teacher);
        REQUIRE(who.activity->id() == activity_id("ACT_TRAIN"));
        REQUIRE(who.activity->name == subject.str());
        REQUIRE(who.activity->index == id.get_value());
        REQUIRE(who.activity->values.at(0) == (known ? 5 : 1));
        REQUIRE(who.activity->moves_total == seconds * 100);
        REQUIRE(who.activity->speed.moves_per_turn() == 100);
        REQUIRE(teacher->op_of_u.owed == credit - cost);
        capture(prefix + "start");
        study(17);
        who.cancel_activity();
        REQUIRE(who.backlog.size() == 1);
        REQUIRE(who.backlog.front()->moves_left == (seconds - 17) * 100);
        capture(prefix + "paused");
        talk_function::start_training(*teacher);
        REQUIRE(who.backlog.empty());
        REQUIRE(who.activity->moves_left == (seconds - 17) * 100);
        REQUIRE(teacher->op_of_u.owed == credit - 2 * cost);
        capture(prefix + "resumed");
        study(seconds - 18);
        REQUIRE(who.activity->moves_left == 100);
        REQUIRE(who.magic->knows_spell(subject) == known);
        if (known) { REQUIRE(who.magic->get_spell(subject).xp() == 0); }
        capture(prefix + "last");
        study(1);
        REQUIRE(who.activity->is_null());
        REQUIRE(who.magic->knows_spell(subject));
        const auto& learned = who.magic->get_spell(subject);
        REQUIRE(learned.get_level() == 0);
        REQUIRE(learned.xp() >= (known ? 5 : 0));
        REQUIRE(learned.xp() <= (known ? 6 : 0));
        REQUIRE(chat.mission_selected == job);
        capture(prefix + "done");
    }
    talk_function::mission_failure(*teacher);
    talk_function::clear_mission(*teacher);
}

/// Board both bicycles through the map API and save at rest and at 500 cm/s.
/// The second pair must keep the same follower in the rear saddle.
TEST_CASE_METHOD(native_saves, "rusty_twilight_vehicle_saves", "[.][crt_native_vehicles]") {
    prepare("CRT Cyclist");
    disable_mapgen = false;
    auto& who = get_avatar();
    auto& here = get_map();
    const auto pos = who.bub_pos();
    const auto board = [&](const auto& prototype) -> vehicle* {
        auto* const bike = here.add_vehicle(vproto_id(prototype), pos, 0_degrees, 85, 0);
        REQUIRE(bike != nullptr);
        here.board_vehicle(pos, &who);
        REQUIRE(who.in_vehicle);
        who.controlling_vehicle = true;
        bike->engine_on = true;
        for (const auto index : bike->engines) { bike->part(index).enabled = true; }
        return bike;
    };

    auto* const bike = board("bicycle_electric");
    capture("stopped");
    bike->velocity = 500;
    capture("moving");
    bike->velocity = 0;
    here.detach_vehicle(bike);
    REQUIRE_FALSE(who.in_vehicle);

    const auto id =
        here.place_npc(pos + point_south, string_id<npc_template>("NPC_evac_shelter_survivor"));
    g->load_npcs();
    auto* const ally = g->find_npc(id);
    REQUIRE(ally != nullptr);
    ally->name = "CRT Ally";
    ally->set_attitude(NPCATT_FOLLOW);
    ally->chatbin.missions.clear();
    ally->chatbin.missions_assigned.clear();
    auto* const tandem = board("tandem");
    const auto rear = pos + point_west;
    ally->setpos(rear);
    here.board_vehicle(rear, ally);
    REQUIRE(ally->in_vehicle);
    capture("tandem");
    tandem->velocity = 500;
    capture("tandem-moving");
}

/// Save the last turn before each promotion and follow a real antifungal
/// dose. The patient keeps the local spores after the systemic infection ends.
TEST_CASE_METHOD(native_saves, "rusty_twilight_fungal_saves", "[.][crt_native_fungus]") {
    prepare("CRT Patient");
    disable_mapgen = false;
    set_time(calendar::turn_zero + 12_hours + 10_turns);
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    auto& pills = who.i_add(item::spawn("antifungal", calendar::turn, item::default_charges_tag{}));
    const auto fungus = efftype_id("fungus");
    const auto spores = efftype_id("spores");
    const auto torso = bodypart_str_id("torso");
    const auto arm = bodypart_str_id("arm_l");
    const auto tick = [&]() -> void {
        who.process_effects();
        calendar::turn += 1_turns;
    };
    const auto promote = [&](const auto seconds, const auto level, const auto& name) -> void {
        who.remove_effect(fungus);
        tick();
        who.add_effect(fungus, time_duration::from_turns(seconds), bodypart_str_id::NULL_ID(),
                       level, false, true);
        REQUIRE(who.get_effect_int(fungus) == level);
        capture(std::string(name) + "_before");
        tick();
        REQUIRE(who.get_effect_int(fungus) == level + 1);
        REQUIRE(to_turns<int>(who.get_effect_dur(fungus)) == seconds + 1);
        capture(std::string(name) + "_after");
    };
    promote(3601, 1, "hour");
    promote(21601, 2, "six");
    who.add_effect(spores, 540_turns, torso, 2, false, true);
    who.add_effect(spores, 340_turns, arm, 3, false, true);
    capture("combined");
    const auto doses = pills.charges;
    who.invoke_item(&pills);
    REQUIRE(pills.charges == doses - 1);
    REQUIRE_FALSE(who.has_effect(fungus));
    REQUIRE(who.get_effect_dur(spores, torso) == 540_turns);
    REQUIRE(who.get_effect_dur(spores, arm) == 340_turns);
    capture("treated");

    // A zero-duration poison row is processed for one more turn.
    const auto poison = efftype_id("badpoison");
    who.add_effect(poison, 1_turns);
    capture("ending");
    tick();
    REQUIRE(who.has_effect(poison));
    REQUIRE(who.get_effect_dur(poison) == 0_turns);
    capture("zero");
    tick();
    REQUIRE_FALSE(who.has_effect(poison));
    capture("expired");
}

/// Prepare a real mask under a hood. Sample the same tile for twelve
/// turns per cloud so the partial charge carries over to the second gas.
TEST_CASE_METHOD(native_saves, "rusty_twilight_filter_saves", "[.][crt_native_filter]") {
    prepare("CRT Filter");
    disable_mapgen = false;
    set_time(calendar::start_of_cataclysm + 91_days + 12_hours);
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    auto& here = get_map();
    const auto tile = who.bub_pos();
    auto spare = item::spawn("mask_gas", calendar::turn, item::default_charges_tag{});
    auto& mask = *spare;
    REQUIRE_FALSE(who.wear_item(std::move(spare), false));
    REQUIRE(who.is_worn(mask));
    const auto protection = [&](const auto mouth, const auto eyes) -> void {
        REQUIRE(who.get_env_resist(bodypart_id("mouth")) == mouth);
        REQUIRE(who.get_env_resist(bodypart_id("eyes")) == eyes);
    };
    REQUIRE(mask.charges == 100);
    REQUIRE_FALSE(mask.is_active());
    protection(1, 1);
    capture("idle");
    const auto sleep = trait_id("SEESLEEP");
    who.set_mutation(sleep);
    protection(1, 9);
    capture("eyelids");
    who.unset_mutation(sleep);
    REQUIRE_FALSE(who.wear_item(item::spawn("hood_fsurvivor"), false));
    protection(1, 11);
    capture("hood");
    who.set_mutation(sleep);
    protection(1, 19);
    capture("both");
    who.unset_mutation(sleep);
    who.invoke_item(&mask);
    REQUIRE(mask.is_active());
    REQUIRE(mask.get_var("overwrite_env_resist", 0) == 16);
    protection(16, 26);
    REQUIRE(here.add_field(tile, fd_fungicidal_gas, 1, 0_turns, false));
    capture("ready");
    const auto expose = [&](const auto elapsed) -> void {
        for (auto turn = 1; turn <= 12; ++turn) {
            iuse::gasmask(&who, &mask, true, tile);
            const auto total = elapsed + turn;
            CAPTURE(total);
            REQUIRE(mask.charges == 100 - total / 7);
            REQUIRE(mask.get_var("gas_absorbed", 0) == total % 7 * 15);
            REQUIRE(mask.is_active());
        }
    };
    expose(0);
    here.remove_field(tile, fd_fungicidal_gas);
    REQUIRE(here.add_field(tile, fd_fungal_haze, 1, 0_turns, false));
    capture("gas");
    expose(12);
    capture("haze");
}

/// Spend the cowl's last charge on activation, then tick it in clean air.
/// Refill it and expose four worn filters, including two unequal copies.
TEST_CASE_METHOD(native_saves, "rusty_twilight_cowl_saves", "[.][crt_native_cowl]") {
    prepare("CRT Cowl");
    disable_mapgen = false;
    set_time(calendar::start_of_cataclysm + 91_days + 12_hours);
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto tile = who.bub_pos();
    const auto wear = [&](const auto& type, const auto charges) -> item& {
        auto gear = item::spawn(type, calendar::turn, charges);
        auto& mask = *gear;
        REQUIRE_FALSE(who.wear_item(std::move(gear), false));
        REQUIRE(who.is_worn(mask));
        return mask;
    };
    const auto protection = [&](const auto mouth, const auto eyes) -> void {
        REQUIRE(who.get_env_resist(bodypart_id("mouth")) == mouth);
        REQUIRE(who.get_env_resist(bodypart_id("eyes")) == eyes);
    };
    auto& cowl = wear("helmet_scavenger", 1);
    REQUIRE(cowl.charges == 1);
    protection(1, 1);
    capture("last");
    who.invoke_item(&cowl);
    REQUIRE(cowl.charges == 0);
    REQUIRE(cowl.is_active());
    protection(15, 15);
    capture("primed");
    iuse::gasmask(&who, &cowl, true, tile);
    REQUIRE_FALSE(cowl.is_active());
    protection(1, 1);
    capture("empty");

    cowl.ammo_set(itype_id("gasfilter_m"), 100);
    auto& first = wear("mask_gas", 20);
    auto& mouth = wear("mask_filter", 30);
    auto& second = wear("mask_gas", 40);
    REQUIRE_FALSE(who.can_wear(*item::spawn("mask_gas")).success());
    for (auto* mask : {&first, &mouth, &second}) {
        who.invoke_item(mask);
        REQUIRE(mask->is_active());
    }
    REQUIRE(cowl.charges == 100);
    protection(40, 33);
    capture("layered");
    who.invoke_item(&cowl);
    REQUIRE(cowl.charges == 99);
    protection(54, 47);
    REQUIRE(get_map().add_field(tile, fd_fungal_haze, 1, 0_turns, false));
    capture("ready");
    for (auto* mask : {&cowl, &first, &mouth, &second}) {
        const auto start = mask->charges;
        for (auto turn = 1; turn <= 7; ++turn) {
            iuse::gasmask(&who, mask, true, tile);
            REQUIRE(mask->get_var("gas_absorbed", 0) == turn % 7 * 15);
        }
        REQUIRE(mask->charges == start - 1);
    }
    protection(54, 47);
    capture("spent");
}

/// Build a cycle with BN's paired cable parts. Compare each local
/// battery before and after a draw, then disconnect two of the vehicles.
TEST_CASE_METHOD(native_saves, "rusty_twilight_cable_saves", "[.][crt_native_cables]") {
    prepare("CRT Circuit");
    disable_mapgen = false;
    set_time(calendar::turn_zero + 12_hours);
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    auto& here = get_map();
    const auto pos = who.bub_pos();
    const auto mount = tripoint_mnt_veh::zero();
    const auto other = tripoint_mnt_veh(0, 1, 0);
    const auto bat = itype_id("battery");
    const auto node = [&](const auto& name, const auto& offset, const auto amount) -> vehicle& {
        auto* const v = here.add_vehicle(vproto_id("none"), pos + offset, 0_degrees, 0, 0, false);
        REQUIRE(v != nullptr);
        v->name = name;
        REQUIRE(v->install_part(mount, vpart_id("frame_vertical"), true) >= 0);
        REQUIRE(v->install_part(other, vpart_id("frame_vertical"), true) >= 0);
        const auto battery = v->install_part(mount, vpart_id("storage_battery"), true);
        REQUIRE(battery >= 0);
        v->part(battery).ammo_set(bat, amount);
        here.add_vehicle_to_cache(v);
        REQUIRE(v->fuel_left(bat, false) == amount);
        REQUIRE(vehicle::find_vehicle(v->abs_ms_location()) == v);
        return *v;
    };
    auto& a = node("Cable A", point(1, -2), 100);
    auto& b = node("Cable B", point(3, -2), 200);
    auto& c = node("Cable C", point(1, 1), 300);
    auto& d = node("Cable D", point(3, 1), 400);
    struct end {
        vehicle& veh;
        tripoint_mnt_veh point;
    };
    const auto link = [&](const auto& id, const end& first, const end& last) -> void {
        auto wire = item::spawn(itype_id(id), calendar::turn, item::default_charges_tag{});
        auto vars = cable_connection_data(*wire);
        vars.con1 = {.state = state_vehicle, .point = first.veh.mount_to_abs(first.point)};
        vars.con2 = {.state = state_vehicle, .point = last.veh.mount_to_abs(last.point)};
        vars.set_vars(wire.get());
        wire->activate();
        REQUIRE(vars.intermap_connection());
        const auto put = [&](const end& local, const end& remote) -> void {
            auto part = vehicle_part(vpart_id(id), local.point, item::spawn(*wire), &local.veh);
            part.target.first = remote.veh.mount_to_abs(remote.point);
            part.target.second = remote.veh.abs_ms_location();
            REQUIRE(local.veh.install_part(local.point, std::move(part)) >= 0);
        };
        put(first, last);
        put(last, first);
    };
    capture("isolated");
    link("jumper_cable", {.veh = a, .point = mount}, {.veh = b, .point = mount});
    link("jumper_cable_heavy", {.veh = b, .point = other}, {.veh = d, .point = mount});
    link("jumper_cable_debug", {.veh = a, .point = other}, {.veh = c, .point = mount});
    link("jumper_cable", {.veh = c, .point = other}, {.veh = d, .point = other});
    capture("cycle");
    REQUIRE(a.fuel_left(bat, true) == 1000);
    REQUIRE(a.discharge_battery(450) == 0);
    capture("draw");
    REQUIRE(a.fuel_left(bat, true) == 550);
    a.shed_loose_parts();
    for (auto* const veh : {&a, &b, &c, &d}) { veh->part_removal_cleanup(); }
    REQUIRE(a.fuel_left(bat, true) == 0);
    REQUIRE(b.fuel_left(bat, true) == 550);
    capture("separated");
    d.shed_loose_parts();
    for (auto* const veh : {&a, &b, &c, &d}) { veh->part_removal_cleanup(); }
    REQUIRE(b.fuel_left(bat, true) == b.fuel_left(bat, false));
    capture("detached");
}

/// Top up a tank and siphon three charges in two real activity turns.
/// Each vessel keeps the poison level of its original water.
TEST_CASE_METHOD(native_saves, "rusty_twilight_tank_saves", "[.][crt_native_tanks]") {
    prepare("CRT Transfer");
    disable_mapgen = false;
    set_time(calendar::start_of_cataclysm + 91_days + 12_hours);
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    auto& here = get_map();
    const auto origin = who.bub_pos();
    const auto mount = tripoint_mnt_veh::zero();
    auto* const veh =
        here.add_vehicle(vproto_id("none"), origin + point(1, 0), 0_degrees, 0, 0, false);
    REQUIRE(veh != nullptr);
    veh->name = "Tank Water";
    REQUIRE(veh->install_part(mount, vpart_id("frame_vertical"), true) == 0);
    REQUIRE(veh->install_part(mount, vpart_id("tank_small"), true) == 1);
    auto& tank = veh->part(1);
    REQUIRE(tank.ammo_set(itype_id("water"), 12) > 0);
    tank.get_base().contents.front().poison = 1;
    here.add_vehicle_to_cache(veh);
    here.build_map_cache(origin.z(), true);
    const auto source = veh->bub_part_location(0);
    REQUIRE(here.veh_at(source));
    const auto carry = [&](const auto n, const auto value) -> item& {
        auto jug = item::spawn("jug_plastic");
        auto liquid = item::spawn("water", calendar::turn, n);
        liquid->poison = value;
        jug->put_in(std::move(liquid));
        return who.i_add(std::move(jug));
    };
    auto& supply = carry(8, 4);
    auto& target = carry(2, 2);
    who.i_add(item::spawn("hose"));
    REQUIRE(who.has_quality(quality_id("HOSE")));
    capture("start");
    REQUIRE(tank.can_reload(&supply.contents.front()));
    supply.contents.front().attempt_detach([&](detached_ptr<item>&& liquid) {
        return tank.fill_with(std::move(liquid));
    });
    supply.on_contents_changed();
    REQUIRE(supply.contents.empty());
    capture("mixed");
    auto transfer = player_activity(activity_id("ACT_FILL_LIQUID"));
    transfer.values = {LST_VEHICLE, 1, LTT_CONTAINER, 3};
    transfer.coords = {bub_to_abs(source)};
    transfer.targets.emplace_back(&target);
    for (auto step = 1; step <= 2; ++step) {
        activity_handlers::fill_liquid_do_turn(&transfer, &who);
        REQUIRE(transfer.is_null() == (step == 2));
        capture("siphon_" + std::to_string(step));
    }
    REQUIRE(tank.ammo_remaining() == 17);
    REQUIRE(target.contents.front().charges == 5);
    REQUIRE(tank.get_base().contents.front().poison == 1);
    REQUIRE(target.contents.front().poison == 2);
}

/// Reserve the hunt before recording any kills. Check the actual dialogue
/// offers on both sides of the quota and the anger threshold after a lie.
TEST_CASE_METHOD(native_saves, "rusty_twilight_claim_saves", "[.][crt_native_claims]") {
    prepare("CRT Claims");
    disable_mapgen = false;
    set_time(calendar::start_of_cataclysm + 91_days + 12_hours);
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto speech = skill_id("speech");
    who.int_max = 8;
    who.per_max = 8;
    who.set_int_bonus(0);
    who.set_per_bonus(0);
    who.set_skill_level(speech, 2);
    who.focus_pool = 100;
    const auto id = get_map().place_npc(
        who.bub_pos() + point_west, string_id<npc_template>("NPC_evac_shelter_survivor"));
    g->load_npcs();
    auto* const giver = g->find_npc(id);
    REQUIRE(giver != nullptr);
    giver->name = "CRT Hunter";
    auto& chat = giver->chatbin;
    chat.missions.clear();
    chat.missions_assigned.clear();
    auto& kills = g->get_kill_tracker();
    kills.clear();
    auto* const hunt = mission::reserve_new(mission_type_id("MISSION_KILL_100_Z"), id);
    REQUIRE(hunt != nullptr);
    giver->add_new_mission(hunt);
    chat.mission_selected = hunt;
    talk_function::assign_mission(*giver);
    who.set_active_mission(*hunt);
    // A former companion can still own the hunt. Keep mutiny out of this test.
    g->remove_npc_follower(id);
    giver->set_fac(faction_id("no_faction"));
    giver->set_attitude(NPCATT_NULL);
    giver->personality.bravery = 0;
    REQUIRE_FALSE(giver->is_player_ally());
    const auto zombie = mtype_id("mon_zombie");
    kills.reset({{zombie, 99}}, {});
    auto d = dialogue();
    d.alpha = &who;
    d.beta = giver;
    const auto report = [](const auto& response) {
        return response.trial.type == TALK_TRIAL_LIE
            && response.success.next_topic.id == "TALK_MISSION_SUCCESS";
    };
    struct sample {
        const char* stage;
        int intelligence;
        int speech;
        int trust;
        int chance;
        int anger = 0;
    };
    const auto even =
        sample{.stage = "even", .intelligence = 8, .speech = 2, .trust = 5, .chance = 50};
    const auto calm = sample{
        .stage = "calm", .intelligence = 9, .speech = 5, .trust = 0, .chance = 0, .anger = 14};
    const auto angry = sample{
        .stage = "angry", .intelligence = 9, .speech = 5, .trust = 0, .chance = 0, .anger = 15};
    const auto configure = [&](const sample& s) -> void {
        giver->int_max = s.intelligence;
        giver->per_max = 8;
        giver->set_int_bonus(0);
        giver->set_per_bonus(0);
        giver->set_skill_level(speech, s.speech);
        giver->personality.aggression = s.anger ? 2 : 0;
        giver->op_of_u = npc_opinion(s.trust, s.anger ? 2 : 0, 0, s.anger, 97);
        d.gen_responses(talk_topic("TALK_MISSION_INQUIRE"));
    };
    const auto inspect = [&](const sample& s) -> talk_response {
        CAPTURE(s.stage);
        configure(s);
        REQUIRE_FALSE(hunt->is_complete(id));
        REQUIRE(kills.kill_count(species_id("ZOMBIE")) == 99);
        REQUIRE(std::ranges::count_if(d.responses, report) == 1);
        const auto& response = *std::ranges::find_if(d.responses, report);
        REQUIRE(response.trial.calc_chance(d) == s.chance);
        return response;
    };
    for (const auto& s :
         {sample{.stage = "zero", .intelligence = 9, .speech = 5, .trust = 0, .chance = 0}, even,
          sample{.stage = "certain", .intelligence = 6, .speech = 2, .trust = 11, .chance = 100},
          calm, angry}) {
        inspect(s);
        capture(s.stage);
    }
    kills.add_monster(zombie);
    configure(even);
    REQUIRE(kills.kill_count(species_id("ZOMBIE")) == 100);
    REQUIRE(hunt->is_complete(id));
    REQUIRE(std::ranges::none_of(d.responses, report));
    REQUIRE(std::ranges::any_of(d.responses, [](const auto& r) {
        return r.trial.type == TALK_TRIAL_NONE && r.success.next_topic.id == "TALK_MISSION_SUCCESS";
    }));
    capture("complete");

    kills.reset({{zombie, 99}}, {});
    for (const auto& s : {calm, angry}) {
        const auto choice = inspect(s);
        REQUIRE_FALSE(choice.trial.roll(d));
        const auto next = choice.failure.apply(d);
        const auto hostile = s.anger == 15;
        REQUIRE(next.id == (hostile ? "TALK_DONE" : "TALK_MISSION_SUCCESS_LIE"));
        REQUIRE(giver->turned_hostile() == hostile);
        REQUIRE(giver->op_of_u.anger == s.anger + 5);
        REQUIRE(giver->op_of_u.trust == -5);
        REQUIRE(giver->op_of_u.value == -1);
        REQUIRE(hunt->in_progress());
        REQUIRE(chat.missions_assigned.size() == 1);
        REQUIRE(chat.missions.empty());
    }
    // Removing the giver can fail the hunt. The avatar's journal must still exist.
    clear_npcs();
}

/// Let BN place the requested gunslinger at a saved cabin. Accepting the
/// deputy badge job makes that specific person an ally before hand-in.
TEST_CASE_METHOD(native_saves, "rusty_twilight_tracker_saves", "[.][crt_native_tracker]") {
    // The mission places its target at (11, 11). Both conversations must
    // be in reach on the same saved tile, even before the first move.
    prepare("CRT Recruit", point(10, 11));
    disable_mapgen = false;
    set_time(calendar::start_of_cataclysm + 91_days + 12_hours);
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto site = project_to<coords::omt>(who.abs_pos());
    ACTIVE_OVERMAP_BUFFER.ter_set(site, oter_id("cabin_north"));
    const auto id = get_map().place_npc(
        who.bub_pos() + point_west, string_id<npc_template>("NPC_evac_shelter_survivor"));
    g->load_npcs();
    auto* const giver = g->find_npc(id);
    REQUIRE(giver != nullptr);
    giver->name = "CRT Hunter";
    auto& chat = giver->chatbin;
    chat.missions.clear();
    chat.missions_assigned.clear();
    auto& kills = g->get_kill_tracker();
    kills.clear();
    auto* const hunt = mission::reserve_new(mission_type_id("MISSION_KILL_100_Z"), id);
    REQUIRE(hunt != nullptr);
    giver->add_new_mission(hunt);
    chat.mission_selected = hunt;
    talk_function::assign_mission(*giver);
    kills.reset({{mtype_id("mon_zombie"), 100}}, {});
    REQUIRE(hunt->is_complete(id));
    talk_function::mission_success(*giver);
    talk_function::clear_mission(*giver);
    REQUIRE(chat.missions.size() == 1);
    auto* const recruit = chat.missions.front();
    REQUIRE(chat.mission_selected == recruit);
    REQUIRE(recruit->mission_id() == mission_type_id("MISSION_RECRUIT_TRACKER"));
    const auto east = who.bub_pos() + point_east;
    REQUIRE(g->critter_at<npc>(east) == nullptr);
    capture("offer");

    talk_function::assign_mission(*giver);
    who.set_active_mission(*recruit);
    REQUIRE(recruit->get_target() == site);
    g->load_npcs();
    auto* const tracker = g->critter_at<npc>(east);
    REQUIRE(tracker != nullptr);
    REQUIRE(tracker->myclass == npc_class_id("NC_COWBOY"));
    REQUIRE_FALSE(tracker->is_player_ally());
    REQUIRE_FALSE(recruit->is_complete(id));
    auto& jobs = tracker->chatbin;
    REQUIRE(jobs.missions.size() == 1);
    auto* const join = jobs.missions.front();
    REQUIRE(join->mission_id() == mission_type_id("MISSION_JOIN_TRACKER"));
    capture("accepted");

    jobs.mission_selected = join;
    talk_function::assign_mission(*tracker);
    who.set_active_mission(*join);
    const auto badge = itype_id("badge_deputy");
    REQUIRE(who.amount_of(badge) == 0);
    REQUIRE_FALSE(join->is_complete(tracker->getID()));
    REQUIRE(tracker->is_player_ally());
    REQUIRE(g->get_follower_list().contains(tracker->getID()));
    REQUIRE(recruit->is_complete(id));
    REQUIRE(who.get_active_missions().size() == 2);
    capture("joined");

    // Use the real success and no-payment options for both reports.
    const auto report = [&](npc& actor) -> void {
        auto d = dialogue();
        d.alpha = &who;
        d.beta = &actor;
        const auto choose = [&](const std::string& topic, const std::string& next) -> void {
            d.gen_responses(talk_topic(topic));
            const auto it = std::ranges::find_if(d.responses, [&](const auto& r) {
                return r.trial.type == TALK_TRIAL_NONE && r.success.next_topic.id == next;
            });
            REQUIRE(it != d.responses.end());
            REQUIRE(it->success.apply(d).id == next);
        };
        choose("TALK_MISSION_INQUIRE", "TALK_MISSION_SUCCESS");
        choose("TALK_MISSION_SUCCESS", "TALK_NONE");
    };
    report(*giver);
    REQUIRE(chat.missions.size() == 1);
    REQUIRE(chat.mission_selected == chat.missions.front());
    REQUIRE(chat.mission_selected->mission_id() == mission_type_id("MISSION_KILL_HORDE_MASTER"));
    REQUIRE(join->in_progress());
    REQUIRE(who.get_active_missions().size() == 1);
    capture("reported");

    who.i_add(item::spawn(badge));
    REQUIRE(join->is_complete(tracker->getID()));
    report(*tracker);
    REQUIRE(who.amount_of(badge) == 0);
    REQUIRE(tracker->is_player_ally());
    REQUIRE(who.get_active_missions().empty());
    REQUIRE(who.get_completed_missions().size() == 3);
    capture("badge");
}

/// Retain a straight, saved route through both 120-square import
/// boundaries. Leave the actual mission spawn table to update_mapgen.
auto store_forest_path(const tripoint_abs_omt& origin, const tripoint_abs_omt& site) -> void {
    auto tile = map(2);
    for (auto col = origin.x(); col <= site.x(); ++col) {
        const auto p = tripoint_abs_omt(col, origin.y(), 0);
        if (p != origin && p != site) { ACTIVE_OVERMAP_BUFFER.ter_set(p, oter_id("field")); }
        tile.load(project_to<coords::sm>(p.xy()), false);
        tile.clear_spawns();
        const auto pave = [&](const tripoint_bub_ms& at) -> void {
            tile.ter_set(at, ter_id("t_floor"));
            tile.furn_set(at, furn_id("f_null"));
            tile.i_clear(at);
            REQUIRE(tile.passable(at));
        };
        for (auto x = 0; x < 24; ++x) { pave(tripoint_bub_ms(x, 0, 0)); }
        if (p == site) {
            for (auto y = 1; y <= 12; ++y) {
                pave(tripoint_bub_ms(11, y, 0));
                pave(tripoint_bub_ms(12, y, 0));
            }
        }
    }
}

auto capture_horde(native_saves& saves, bool linked) -> void {
    saves.prepare("CRT Horde");
    disable_mapgen = false;
    set_time(calendar::start_of_cataclysm + 91_days + 12_hours);
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto origin = project_to<coords::omt>(who.abs_pos());
    const auto site = origin + tripoint_rel_omt(11, 0, 0);
    auto& om = ACTIVE_OVERMAP_BUFFER;
    const auto forest = oter_id("forest");
    const auto field = oter_id("field");
    for (auto y = -60; y <= 60; ++y) {
        for (auto x = -60; x <= 60; ++x) {
            const auto p = origin + tripoint_rel_omt(x, y, 0);
            if (om.ter(p) == forest) { om.ter_set(p, field); }
        }
    }
    om.ter_set(site, forest);
    if (linked) { store_forest_path(origin, site); }
    const auto id = get_map().place_npc(
        who.bub_pos() + point_west, string_id<npc_template>("NPC_evac_shelter_survivor"));
    g->load_npcs();
    auto* const giver = g->find_npc(id);
    REQUIRE(giver != nullptr);
    giver->name = "CRT Hunter";
    auto& chat = giver->chatbin;
    chat.missions.clear();
    chat.missions_assigned.clear();
    auto* const hunt = mission::reserve_new(mission_type_id("MISSION_KILL_HORDE_MASTER"), id);
    REQUIRE(hunt != nullptr);
    giver->add_new_mission(hunt);
    chat.mission_selected = hunt;
    auto& kills = g->get_kill_tracker();
    kills.clear();
    saves.capture("offer");
    talk_function::assign_mission(*giver);
    who.set_active_mission(*hunt);
    REQUIRE(hunt->get_target() == site);
    REQUIRE(giver->is_player_ally());
    REQUIRE_FALSE(hunt->is_complete(id));
    saves.capture("assigned");
    if (linked) {
        clear_npcs();
        return;
    }

    // Materialize the mission's saved spawn points, then put the ally
    // one square west, across the overmap border from the forest.
    disable_mapgen = true;
    g->place_player_overmap(site);
    disable_mapgen = false;
    const auto west = who.bub_pos() + point_west;
    const auto east = who.bub_pos() + point_east;
    for (const auto& p : {west, who.bub_pos(), east}) {
        get_map().ter_set(p, ter_id("t_floor"));
        get_map().furn_set(p, furn_id("f_null"));
        get_map().i_clear(p);
    }
    giver->setpos(west);
    g->load_npcs();
    REQUIRE(g->critter_at<npc>(west) == giver);
    auto* target = static_cast<monster*>(nullptr);
    auto extras = 0;
    for (auto& mon : g->all_monsters()) {
        if (mon.mission_id == hunt->get_id()) {
            REQUIRE(target == nullptr);
            target = &mon;
        } else if (project_to<coords::omt>(mon.abs_pos()) == site) {
            ++extras;
        }
    }
    CAPTURE(extras);
    REQUIRE(extras > 0);
    REQUIRE(target != nullptr);
    const auto master = mtype_id("mon_zombie_master");
    REQUIRE(target->type->id == master);
    REQUIRE(target->unique_name == "Demonic Soul");
    auto& decoy = spawn_test_monster(master.str(), east);
    decoy.unique_name = target->unique_name;
    REQUIRE(decoy.mission_id == -1);
    saves.capture("nearby");
    decoy.die(&who);
    g->cleanup_dead();
    REQUIRE(kills.kill_count(master) == 1);
    REQUIRE_FALSE(hunt->is_complete(id));
    REQUIRE(hunt->get_target() == site);
    saves.capture("decoy");
    target->die(&who);
    g->cleanup_dead();
    REQUIRE(kills.kill_count(master) == 2);
    REQUIRE(hunt->is_complete(id));
    REQUIRE(hunt->get_target() == giver->abs_omt_pos());
    REQUIRE(hunt->get_target() != site);
    saves.capture("slain");
    auto d = dialogue();
    d.alpha = &who;
    d.beta = giver;
    const auto choose = [&](const std::string& topic, const std::string& next) -> void {
        d.gen_responses(talk_topic(topic));
        const auto it = std::ranges::find_if(d.responses, [&](const auto& r) {
            return r.trial.type == TALK_TRIAL_NONE && r.success.next_topic.id == next;
        });
        REQUIRE(it != d.responses.end());
        REQUIRE(it->success.apply(d).id == next);
    };
    const auto before = giver->op_of_u;
    const auto likes = giver->get_faction()->likes_u;
    choose("TALK_MISSION_INQUIRE", "TALK_MISSION_SUCCESS");
    REQUIRE(giver->op_of_u.value == before.value + 11);
    REQUIRE(giver->get_faction()->likes_u == likes + 6);
    choose("TALK_MISSION_SUCCESS", "TALK_NONE");
    REQUIRE(giver->op_of_u.trust == before.trust + 12);
    REQUIRE(giver->op_of_u.fear == before.fear - 1);
    REQUIRE(giver->op_of_u.value == before.value + 27);
    REQUIRE(giver->op_of_u.anger == before.anger - 2);
    REQUIRE(giver->op_of_u.owed == before.owed);
    REQUIRE(chat.missions.empty());
    REQUIRE(chat.missions_assigned.empty());
    REQUIRE(chat.mission_selected == nullptr);
    REQUIRE(who.get_active_missions().empty());
    REQUIRE(who.get_completed_missions().size() == 1);
    saves.capture("reported");
}

/// Give the real horde assignment one eligible forest. A second master
/// shares its display name but never receives the mission UID.
TEST_CASE_METHOD(native_saves, "rusty_twilight_horde_saves", "[.][crt_native_horde]") {
    capture_horde(*this, false);
}

/// Save an already visited route so a reader can find the dormant
/// mission-tagged spawns in the remote forest before the player arrives.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_linked_horde_saves", "[.][crt_native_horde_linked]") {
    capture_horde(*this, true);
}

enum class animal_job { wolves, cats, dog };

/// A nearby animal of the same species has no mission UID. Load the
/// original mapgen spawns and report only after the real objective is met.
auto capture_animals(native_saves& saves, animal_job which) -> void {
    const auto hunt = which == animal_job::wolves;
    const auto dog = which == animal_job::dog;
    const auto mission_name =
        hunt  ? "MISSION_ISHERWOOD_JESSE_1"
        : dog ? "MISSION_RESCUE_DOG"
              : "MISSION_ISHERWOOD_CLAIRE_3";
    const auto species = mtype_id(hunt ? "mon_wolf" : dog ? "mon_dog" : "mon_cat");
    saves.prepare("CRT Animals");
    disable_mapgen = false;
    set_time(calendar::start_of_cataclysm + 91_days + 12_hours);
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto origin = project_to<coords::omt>(who.abs_pos());
    auto& om = ACTIVE_OVERMAP_BUFFER;
    const auto grove = origin + tripoint_rel_omt(11, 0, 0);
    if (!dog) {
        const auto terrain = hunt ? "forest_thick" : "cabin_isherwood";
        for (auto y = -20; y <= 20; ++y) {
            for (auto x = -20; x <= 20; ++x) {
                const auto p = origin + tripoint_rel_omt(x, y, 0);
                if (om.check_ot(terrain, ot_match_type::type, p)) {
                    om.ter_set(p, oter_id("field"));
                }
            }
        }
        om.ter_set(grove, oter_id(hunt ? "forest_thick" : "cabin_isherwood_north"));
    }
    const auto id = get_map().place_npc(
        who.bub_pos() + point_west, string_id<npc_template>("NPC_evac_shelter_survivor"));
    g->load_npcs();
    auto* const giver = g->find_npc(id);
    REQUIRE(giver != nullptr);
    giver->name = "CRT Keeper";
    auto& chat = giver->chatbin;
    chat.missions.clear();
    chat.missions_assigned.clear();
    auto* const job = mission::reserve_new(mission_type_id(mission_name), id);
    REQUIRE(job != nullptr);
    giver->add_new_mission(job);
    chat.mission_selected = job;
    auto& kills = g->get_kill_tracker();
    kills.clear();
    saves.capture("offer");
    talk_function::assign_mission(*giver);
    who.set_active_mission(*job);
    const auto site = job->get_target();
    REQUIRE(job->has_target());
    if (!dog) { REQUIRE(site == grove); }
    REQUIRE_FALSE(job->is_complete(id));
    saves.capture("assigned");
    auto& unrelated = spawn_test_monster(species.str(), who.bub_pos() + point_east);
    REQUIRE(unrelated.mission_id == -1);
    REQUIRE_FALSE(job->is_complete(id));
    if (hunt) {
        unrelated.die(&who);
        g->cleanup_dead();
        REQUIRE(kills.kill_count(species) == 1);
    }
    REQUIRE_FALSE(job->is_complete(id));
    REQUIRE(job->get_target() == site);
    saves.capture("decoy");

    disable_mapgen = true;
    g->place_player_overmap(site);
    disable_mapgen = false;
    const auto west = who.bub_pos() + point_west;
    for (const auto& p : {west, who.bub_pos()}) {
        get_map().ter_set(p, ter_id("t_floor"));
        get_map().furn_set(p, furn_id("f_null"));
        get_map().i_clear(p);
    }
    giver->setpos(west);
    g->load_npcs();
    REQUIRE(g->critter_at<npc>(west) == giver);
    const auto tagged = [&]() {
        auto positions = std::vector<tripoint_bub_ms>();
        for (const auto& m : g->all_monsters()) {
            if (m.mission_id == job->get_id()) { positions.push_back(m.bub_pos()); }
        }
        return positions;
    };
    const auto group = tagged();
    CAPTURE(group.size());
    REQUIRE(group.size() >= (hunt ? 4u : dog ? 1u : 3u));
    REQUIRE(group.size() <= (hunt ? 8u : dog ? 1u : 6u));
    auto* const target = g->critter_at<monster>(group.front());
    REQUIRE(target != nullptr);
    REQUIRE(target->type->id == species);
    REQUIRE(job->is_complete(id) == !hunt);
    if (!hunt) {
        REQUIRE_FALSE(job->is_complete(who.getID()));
        REQUIRE(target->friendly == (dog ? -1 : 0));
    }
    saves.capture("nearby");
    if (hunt) {
        target->die(&who);
        g->cleanup_dead();
        REQUIRE(kills.kill_count(species) == 2);
        REQUIRE(tagged().size() + 1 == group.size());
        REQUIRE(job->get_target() == giver->abs_omt_pos());
        REQUIRE(job->is_complete(id));
        saves.capture("slain");
    }
    const auto before = tagged();
    auto d = dialogue();
    d.alpha = &who;
    d.beta = giver;
    const auto choose = [&](const std::string& topic, const std::string& next) -> void {
        d.gen_responses(talk_topic(topic));
        const auto it = std::ranges::find_if(d.responses, [&](const auto& r) {
            return r.trial.type == TALK_TRIAL_NONE && r.success.next_topic.id == next;
        });
        REQUIRE(it != d.responses.end());
        REQUIRE(it->success.apply(d).id == next);
    };
    choose("TALK_MISSION_INQUIRE", "TALK_MISSION_SUCCESS");
    choose("TALK_MISSION_SUCCESS", "TALK_NONE");
    REQUIRE(tagged() == before);
    REQUIRE(chat.missions_assigned.empty());
    REQUIRE(who.get_active_missions().empty());
    REQUIRE(who.get_completed_missions().size() == 1);
    if (hunt) {
        REQUIRE(chat.missions.size() == 1);
        REQUIRE(
            chat.missions.front()->mission_id() == mission_type_id("MISSION_ISHERWOOD_JESSE_2"));
    } else {
        REQUIRE(chat.missions.empty());
    }
    saves.capture("reported");
}

/// Kill an unmarked wolf first, then one member of the mission's pack.
TEST_CASE_METHOD(native_saves, "rusty_twilight_wolves_saves", "[.][crt_native_wolves]") {
    capture_animals(*this, animal_job::wolves);
}

/// Check whether finding the marked cats requires trapping one in the supplied cage.
TEST_CASE_METHOD(native_saves, "rusty_twilight_cats_saves", "[.][crt_native_cats]") {
    capture_animals(*this, animal_job::cats);
}

/// Use the actual nearest-city search, dog whistle and friendly dog spawn.
TEST_CASE_METHOD(native_saves, "rusty_twilight_dog_saves", "[.][crt_native_dog]") {
    capture_animals(*this, animal_job::dog);
}

/// Save a visited path and one eligible site, with enough room for the
/// original pack generator to place every member around its anchor.
auto store_animal_path(const tripoint_abs_omt& origin, const tripoint_abs_omt& site, bool jesse)
    -> void {
    auto& om = ACTIVE_OVERMAP_BUFFER;
    const auto terrain = jesse ? "forest_thick" : "cabin_isherwood";
    for (auto y = -20; y <= 20; ++y) {
        for (auto x = -20; x <= 20; ++x) {
            const auto p = origin + tripoint_rel_omt(x, y, 0);
            if (om.check_ot(terrain, ot_match_type::type, p)) { om.ter_set(p, oter_id("field")); }
        }
    }
    om.ter_set(site, oter_id(jesse ? "forest_thick" : "cabin_isherwood_north"));
    store_forest_path(origin, site);
    auto tile = map(2);
    tile.load(project_to<coords::sm>(site.xy()), false);
    for (auto y = 1; y < 24; ++y) {
        for (auto x = 0; x < 24; ++x) {
            const auto p = tripoint_bub_ms(x, y, 0);
            tile.ter_set(p, ter_id("t_floor"));
            tile.furn_set(p, furn_id("f_null"));
            tile.i_clear(p);
        }
    }
}

/// Use the same completion and volunteer responses as the animal saves.
auto report_animal(npc& keeper) -> void {
    auto d = dialogue();
    d.alpha = &get_avatar();
    d.beta = &keeper;
    const auto choose = [&](const std::string& topic, const std::string& next) {
        d.gen_responses(talk_topic(topic));
        const auto it = std::ranges::find_if(d.responses, [&](const auto& r) {
            return r.trial.type == TALK_TRIAL_NONE && r.success.next_topic.id == next;
        });
        REQUIRE(it != d.responses.end());
        REQUIRE(it->success.apply(d).id == next);
    };
    choose("TALK_MISSION_INQUIRE", "TALK_MISSION_SUCCESS");
    choose("TALK_MISSION_SUCCESS", "TALK_NONE");
    REQUIRE(keeper.chatbin.missions_assigned.empty());
}

/// Approach an isolated member of the litter so the real capture action
/// can select exactly one target and resolve its normal escape rolls.
auto catch_one_cat(native_saves& saves, mission& job, item& cage) -> void {
    auto& who = get_avatar();
    auto& here = get_map();
    REQUIRE(get_option<bool>("AUTOSELECT_SINGLE_VALID_TARGET"));
    const auto find_space = [&]() -> std::optional<tripoint_bub_ms> {
        for (const auto& mon : g->all_monsters()) {
            if (mon.mission_id != job.get_id()) { continue; }
            for (const auto& p : here.points_in_radius(mon.bub_pos(), 1)) {
                if (!g->is_empty(p)) { continue; }
                auto count = 0;
                for (const auto& q : here.points_in_radius(p, 1)) {
                    if (g->critter_at<monster>(q)) { ++count; }
                }
                if (count == 1) { return p; }
            }
        }
        return std::nullopt;
    };
    const auto approach = find_space();
    REQUIRE(approach);
    who.setpos(*approach);
    REQUIRE_FALSE(cage.has_var("contained_name"));
    who.set_moves(100);
    saves.capture("nearby");
    // Pin only the two capture rolls. Saving and map generation use
    // the normal stream, and both attempts go through inventory use.
    const auto attempt = [&](unsigned int seed) {
        const auto roll = rng_scope{seed};
        who.set_moves(100);
        avatar_action::use_item(who, &cage);
    };
    attempt(29300);
    REQUIRE(who.get_moves() == 0);
    REQUIRE_FALSE(cage.has_var("contained_name"));
    REQUIRE_FALSE(cage.has_var("contained_json"));
    saves.capture("escaped");
    attempt(1);
    REQUIRE(who.get_moves() == 100);
    REQUIRE(cage.has_var("contained_name"));
    REQUIRE(cage.has_var("contained_json"));
    REQUIRE(cage.has_var("weight"));
}

enum class animal_journey { first, blocked, claire, carrier };

/// Start at the original offer. Both hunts use the same saved forest,
/// so the old pack cannot substitute for the new mission's animals.
auto capture_animal_journey(native_saves& saves, animal_journey which) -> void {
    const auto carrier = which == animal_journey::carrier;
    const auto blocked = which == animal_journey::blocked;
    const auto jesse = which == animal_journey::first || blocked;
    saves.prepare("CRT Journey");
    disable_mapgen = false;
    set_time(calendar::start_of_cataclysm + 91_days + 12_hours);
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    auto& kills = g->get_kill_tracker();
    kills.clear();
    const auto home = who.abs_omt_pos();
    if (carrier) { REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false)); }
    const auto site = home + tripoint_rel_omt(jesse || carrier ? 16 : 11, 0, 0);
    store_animal_path(home, site, jesse);
    const auto id = get_map().place_npc(
        who.bub_pos() + point_west, string_id<npc_template>("NPC_evac_shelter_survivor"));
    g->load_npcs();
    auto* const keeper = g->find_npc(id);
    REQUIRE(keeper != nullptr);
    keeper->name = "CRT Keeper";
    auto& chat = keeper->chatbin;
    chat.missions.clear();
    chat.missions_assigned.clear();
    const auto first = mission_type_id(
        jesse ? "MISSION_ISHERWOOD_JESSE_1" : "MISSION_ISHERWOOD_CLAIRE_3");
    auto* const offer = mission::reserve_new(first, id);
    REQUIRE(offer != nullptr);
    keeper->add_new_mission(offer);
    chat.mission_selected = offer;
    const auto cage = itype_id("chicken_cage");
    const auto tack = itype_id("horse_tack");
    const auto book = itype_id("isherwood_herbal_remedies");
    REQUIRE(who.amount_of(cage) == 0);
    REQUIRE(who.amount_of(tack) == 0);
    saves.capture("offer");
    const auto visit = [&](const tripoint_abs_omt& destination) {
        disable_mapgen = true;
        g->place_player_overmap(destination);
        disable_mapgen = false;
        REQUIRE(who.abs_omt_pos() == destination);
    };
    const auto assign = [&](mission& job) {
        chat.mission_selected = &job;
        talk_function::assign_mission(*keeper);
        who.set_active_mission(job);
        REQUIRE(job.get_target() == site);
        REQUIRE(job.in_progress());
        REQUIRE_FALSE(job.is_complete(id));
        REQUIRE(chat.missions.empty());
        REQUIRE(chat.missions_assigned.size() == 1);
    };
    const auto marked = [&](const mission& job) {
        auto positions = std::vector<tripoint_bub_ms>();
        for (const auto& mon : g->all_monsters()) {
            if (mon.mission_id == job.get_id()) { positions.push_back(mon.bub_pos()); }
        }
        return positions;
    };
    const auto hunt = [&](mission& job, const mtype_id& kind, bool second) {
        visit(site);
        const auto pack = marked(job);
        CAPTURE(pack.size());
        REQUIRE(pack.size() >= (second ? 3u : 4u));
        REQUIRE(pack.size() <= (second ? 6u : 8u));
        REQUIRE_FALSE(job.is_complete(id));
        auto* const target = g->critter_at<monster>(pack.front());
        REQUIRE(target != nullptr);
        REQUIRE(target->type->id == kind);
        saves.capture(second ? "polyps" : "wolves");
        target->die(&who);
        g->cleanup_dead();
        REQUIRE(kills.kill_count(kind) == 1);
        REQUIRE(marked(job).size() + 1 == pack.size());
        REQUIRE(job.is_complete(id));
        visit(home);
        g->load_npcs();
        REQUIRE(g->critter_at<npc>(who.bub_pos() + point_west) == keeper);
        REQUIRE(job.is_complete(id));
    };
    assign(*offer);
    REQUIRE(who.amount_of(cage) == (jesse ? 0 : 1));
    saves.capture("assigned");
    if (!jesse) {
        visit(site);
        const auto group = marked(*offer);
        REQUIRE(group.size() >= 3);
        REQUIRE(group.size() <= 6);
        REQUIRE(offer->is_complete(id));
        REQUIRE_FALSE(offer->is_complete(who.getID()));
        if (carrier) {
            const auto get_cage = [&]() -> item& {
                const auto matches = who.items_with([&](const auto& it) {
                    return it.typeId() == cage;
                });
                REQUIRE(matches.size() == 1);
                return *matches.front();
            };
            const auto entrance = who.bub_pos();
            catch_one_cat(saves, *offer, get_cage());
            REQUIRE(marked(*offer).size() + 1 == group.size());
            REQUIRE(offer->is_complete(id));
            saves.capture("caught");
            // Overmap travel preserves the offset within the local map.
            who.setpos(entrance);
            visit(home);
            g->load_npcs();
            REQUIRE(g->critter_at<npc>(who.bub_pos() + point_west) == keeper);
            REQUIRE(marked(*offer).empty());
            REQUIRE_FALSE(offer->is_complete(id));
            REQUIRE(offer->in_progress());
            auto& held = get_cage();
            const auto payload = held.get_var("contained_json", "");
            REQUIRE_FALSE(payload.empty());
            who.set_moves(100);
            saves.capture("home");
            const auto release = who.bub_pos() + point_east;
            REQUIRE(g->is_empty(release));
#if defined(CATA_SDL)
            // Press the actual direction keys at the placement prompt.
            // West is occupied by the quest giver. East is clear.
            const auto place = [&](SDL_Keycode key, const std::string& name) {
                auto event = SDL_Event{};
                event.key.type = SDL_EVENT_KEY_DOWN;
                event.key.key = key;
                event.key.down = true;
                REQUIRE(SDL_PushEvent(&event));
                avatar_action::use_item(who, &held);
                REQUIRE(inp_mngr.get_previously_pressed_key() == inp_mngr.get_keycode(name));
                REQUIRE(who.get_moves() == 100);
            };
            place(SDLK_ESCAPE, "ESC");
            REQUIRE(held.get_var("contained_json", "") == payload);
            place(SDLK_LEFT, "LEFT");
#else
            // Non-graphical tests have no initialized terminal input queue.
            REQUIRE_FALSE(held.release_monster(who.bub_pos() + point_west, 0));
#endif
            REQUIRE(who.get_moves() == 100);
            REQUIRE(held.get_var("contained_json", "") == payload);
            REQUIRE(marked(*offer).empty());
            REQUIRE_FALSE(offer->is_complete(id));
            saves.capture("blocked");
#if defined(CATA_SDL)
            place(SDLK_RIGHT, "RIGHT");
#else
            who.invoke_item(&held, release);
#endif
            REQUIRE(who.get_moves() == 100);
            REQUIRE_FALSE(held.has_var("contained_name"));
            REQUIRE_FALSE(held.has_var("contained_json"));
            REQUIRE_FALSE(held.has_var("weight"));
            REQUIRE(marked(*offer).size() == 1);
            const auto* const cat = g->critter_at<monster>(release);
            REQUIRE(cat != nullptr);
            REQUIRE(cat->type->id == mtype_id("mon_cat"));
            REQUIRE(cat->mission_id == offer->get_id());
            REQUIRE(offer->is_complete(id));
            saves.capture("released");
            report_animal(*keeper);
            REQUIRE(marked(*offer).size() == 1);
            REQUIRE(who.amount_of(cage) == 1);
            REQUIRE(who.amount_of(book) == 1);
            REQUIRE(who.get_completed_missions().size() == 1);
            saves.capture("reported");
            return;
        }
        keeper->setpos(who.bub_pos() + point_west);
        g->load_npcs();
        REQUIRE(g->critter_at<npc>(who.bub_pos() + point_west) == keeper);
        saves.capture("nearby");
        report_animal(*keeper);
        REQUIRE(marked(*offer) == group);
        REQUIRE(who.amount_of(cage) == 1);
        REQUIRE(who.amount_of(book) == 1);
        REQUIRE(who.get_value("npctalk_var_general_recruit_u_did_claire_missions") == "yes");
        REQUIRE(who.get_completed_missions().size() == 1);
        saves.capture("reported");
        return;
    }
    hunt(*offer, mtype_id("mon_wolf"), false);
    saves.capture("slain");
    report_animal(*keeper);
    REQUIRE(who.amount_of(tack) == 1);
    REQUIRE(chat.missions.size() == 1);
    auto* const follow = chat.missions.front();
    REQUIRE(follow != nullptr);
    REQUIRE(follow->mission_id() == mission_type_id("MISSION_ISHERWOOD_JESSE_2"));
    REQUIRE(follow->get_id() != offer->get_id());
    REQUIRE_FALSE(follow->has_target());
    saves.capture("offered");
    assign(*follow);
    saves.capture("accepted");
    hunt(*follow, mtype_id("mon_flying_polyp"), true);
    const auto stall = who.bub_pos() + point(3, 0);
    for (auto y = -3; y <= 3; ++y) {
        for (auto x = -3; x <= 3; ++x) {
            const auto p = who.bub_pos() + point(x, y);
            if (p != who.bub_pos() && p != keeper->bub_pos() && (blocked || p != stall)) {
                get_map().ter_set(p, ter_id("t_wall"));
            }
        }
    }
    saves.capture("ready");
    report_animal(*keeper);
    REQUIRE(who.get_active_missions().empty());
    REQUIRE(who.get_completed_missions().size() == 2);
    REQUIRE(chat.missions.empty());
    REQUIRE(who.amount_of(tack) == 1);
    REQUIRE(who.get_value("npctalk_var_general_recruit_u_did_jesse_missions") == "yes");
    auto horses = 0;
    for (const auto& mon : g->all_monsters()) {
        if (mon.type->id != mtype_id("mon_horse")) { continue; }
        ++horses;
        REQUIRE(mon.bub_pos() == stall);
        REQUIRE(mon.unique_name == "Steve");
        REQUIRE(mon.friendly == -1);
        REQUIRE(mon.mission_id == -1);
        REQUIRE(mon.has_effect(efftype_id("pet")));
        REQUIRE_FALSE(mon.has_effect(efftype_id("pacified")));
    }
    REQUIRE(horses == (blocked ? 0 : 1));
    saves.capture("reported");
}

/// Report two actual hunts and check the named horse at the only free square.
TEST_CASE_METHOD(native_saves, "rusty_twilight_jesse_saves", "[.][crt_native_jesse]") {
    capture_animal_journey(*this, animal_journey::first);
}

/// A full stable prevents the horse spawn without undoing the second report.
TEST_CASE_METHOD(native_saves, "rusty_twilight_jesse_full_saves", "[.][crt_native_jesse_full]") {
    capture_animal_journey(*this, animal_journey::blocked);
}

/// Check the cage on acceptance and the original journal with a living cat.
TEST_CASE_METHOD(native_saves, "rusty_twilight_claire_saves", "[.][crt_native_claire]") {
    capture_animal_journey(*this, animal_journey::claire);
}

/// Rank nearby cities by their bounds and prove that a single house on
/// the selected city's edge wins over a nearer house in the smaller city.
/// Carry one marked cat back to the stationary keeper. The mission only
/// becomes reportable at home after the same physical cage is opened.
TEST_CASE_METHOD(native_saves, "rusty_twilight_cat_carrier", "[.][crt_native_cat_carrier]") {
    capture_animal_journey(*this, animal_journey::carrier);
}

enum class city_job { rescue, loss, mother, escort, recall, leave, stairs };

/// The rescue route has a continuous floor through the house and the
/// intervening submaps. All walking, planning and unloading use BN.
auto prepare_return_path(const tripoint_abs_omt& home, const tripoint_abs_omt& edge) -> void {
    auto tile = map(2);
    for (auto x = home.x(); x <= edge.x(); ++x) {
        const auto site = tripoint_abs_omt(x, home.y(), home.z());
        tile.load(project_to<coords::sm>(site.xy()), false);
        const auto width = site == edge ? 24 : 4;
        for (auto i = 0; i < 24; ++i) {
            for (auto j = 0; j < width; ++j) {
                const auto p = tripoint_bub_ms(i, j, 0);
                tile.ter_set(p, ter_id("t_floor"));
                tile.furn_set(p, furn_id("f_null"));
                tile.i_clear(p);
            }
        }
    }
}

struct dog_return {
    city_job choice;
    npc& keeper;
    mission& job;
};

/// Use matching stair tiles on two floors and clear their surroundings.
auto prepare_dog_stairs(const tripoint_bub_ms& bottom, int radius) -> void {
    auto& here = get_map();
    const auto top = bottom + tripoint_rel_ms(0, 0, 1);
    for (const auto& center : {bottom, top}) {
        for (const auto& at : here.points_in_radius(center, radius)) {
            here.ter_set(at, ter_id("t_floor"));
            here.furn_set(at, furn_id("f_null"));
            here.i_clear(at);
        }
    }
    here.ter_set(bottom, ter_id("t_stairs_up"));
    here.ter_set(top, ter_id("t_stairs_down"));
}

/// Rebuild both floors after editing the surroundings or moving the avatar.
auto reset_stair_path() -> void {
    auto& here = get_map();
    for (const auto z : {0, 1}) {
        here.invalidate_map_cache(z);
        here.build_map_cache(z, true);
    }
    Pathfinding::clear_d_maps();
    Pathfinding::mark_dirty_z_cache();
    g->clear_turn_los_blocker_cache();
}

auto use_stairs(const tripoint_bub_ms& destination) -> void {
    auto& who = get_avatar();
    who.set_moves(100);
    g->vertical_move(destination.z() - who.bub_pos().z(), false);
    REQUIRE(who.get_moves() == 0);
    REQUIRE(who.bub_pos() == destination);
    reset_stair_path();
}

/// Compare mounted stairs and ladders with a tiny rider who can ride all
/// three species. The input handler checks the flags on the departure tile
/// before passing allowed steps to game::vertical_move.
TEST_CASE_METHOD(native_saves, "rusty_twilight_mount_stairs", "[.][crt_native_mount_stairs]") {
    prepare("CRT Stairs", point(10, 10));
    auto& who = get_avatar();
    auto& here = get_map();
    who.set_skill_level(skill_id("survival"), 4);
    who.set_mutation(trait_id("SMALL2"));
    const auto bottom = who.bub_pos() + point_east;
    const auto top = bottom + tripoint_rel_ms(0, 0, 1);
    prepare_dog_stairs(bottom, 6);
    reset_stair_path();
    const auto ride = [&](const char* type, const char* name) {
        auto* const pet = g->place_critter_at(mtype_id(type), bottom);
        REQUIRE(pet != nullptr);
        pet->make_pet();
        pet->unique_name = name;
        REQUIRE(who.can_mount(*pet));
        who.mount_creature(*pet);
        who.set_moves(100);
        REQUIRE(who.is_mounted());
        REQUIRE(who.bub_pos() == bottom);
        disable_mapgen = false;
    };
    const auto save = [&](const std::string& stage, const tripoint_bub_ms& at) {
        REQUIRE(who.is_mounted());
        REQUIRE(who.bub_pos() == at);
        REQUIRE(who.mounted_creature->bub_pos() == at);
        REQUIRE(who.get_moves() == 100);
        capture(stage);
    };
    const auto ladder = [&] {
        here.ter_set(bottom, ter_id("t_ladder_up"));
        here.ter_set(top, ter_id("t_ladder_down"));
        reset_stair_path();
        REQUIRE(here.has_flag("DIFFICULT_Z", bottom));
        REQUIRE(here.has_flag("DIFFICULT_Z", top));
    };
    SECTION("horses cannot use either crossing") {
        ride("mon_horse", "Willow");
        REQUIRE_FALSE(who.mounted_creature->has_flag(MF_MOUNTABLE_STAIRS));
        REQUIRE_FALSE(who.mounted_creature->has_flag(MF_MOUNTABLE_LADDER));
        REQUIRE_FALSE(who.mounted_creature->has_flag(MF_FLIES));
        save("horse", bottom);
        ladder();
        save("horse_ladder", bottom);
    }
    SECTION("dogs can use stairs but not ladders") {
        ride("mon_dog", "Cedar");
        REQUIRE(who.mounted_creature->has_flag(MF_MOUNTABLE_STAIRS));
        REQUIRE_FALSE(who.mounted_creature->has_flag(MF_MOUNTABLE_LADDER));
        REQUIRE_FALSE(who.mounted_creature->has_flag(MF_FLIES));
        save("dog", bottom);
        g->vertical_move(1, false);
        save("climbed", top);
        here.ter_set(bottom, ter_id("t_wall"));
        reset_stair_path();
        g->vertical_move(-1, false);
        save("blocked", top);
        here.ter_set(bottom, ter_id("t_stairs_up"));
        reset_stair_path();
        g->vertical_move(-1, false);
        save("returned", bottom);
        ladder();
        save("dog_ladder", bottom);
    }
    SECTION("a flying bee can use a ladder in either direction") {
        ride("mon_bee", "Amber");
        REQUIRE(who.mounted_creature->has_flag(MF_FLIES));
        REQUIRE_FALSE(who.mounted_creature->has_flag(MF_MOUNTABLE_LADDER));
        ladder();
        save("bee", bottom);
        g->vertical_move(1, false);
        save("flew", top);
        g->vertical_move(-1, false);
        save("landed", bottom);
    }
}

/// An occupied landing calls for a decision only when its stairs are offset.
/// In test mode the unanswered prompt is declined. Aligned stairs instead
/// move both rider and dog past the zombie to the only free square.
TEST_CASE_METHOD(native_saves, "rusty_twilight_mount_push", "[.][crt_native_mount_push]") {
    prepare("CRT Landing", point(6, 6));
    auto& who = get_avatar();
    auto& here = get_map();
    who.set_skill_level(skill_id("survival"), 4);
    who.set_mutation(trait_id("SMALL2"));
    const auto bottom = who.bub_pos() + point_east;
    const auto direct = bottom + tripoint_rel_ms(0, 0, 1);
    prepare_dog_stairs(bottom, 6);
    auto* const dog = g->place_critter_at(mtype_id("mon_dog"), bottom);
    REQUIRE(dog != nullptr);
    dog->make_pet();
    dog->unique_name = "Cedar";
    REQUIRE(who.can_mount(*dog));
    who.mount_creature(*dog);
    who.set_moves(100);
    REQUIRE(who.is_mounted());
    disable_mapgen = false;
    const auto block = [&](const tripoint_bub_ms& landing) {
        for (const auto& at : here.points_in_radius(landing, 1)) {
            here.ter_set(at, ter_id("t_wall"));
        }
        here.ter_set(landing, ter_id("t_stairs_down"));
        here.ter_set(landing + point_east, ter_id("t_floor"));
        reset_stair_path();
        auto* const enemy = g->place_critter_at(mtype_id("mon_zombie"), landing);
        REQUIRE(enemy != nullptr);
        REQUIRE(enemy->friendly == 0);
    };
    SECTION("aligned stairs") {
        block(direct);
        capture("aligned");
        g->vertical_move(1, false);
        REQUIRE(who.bub_pos() == direct + point_east);
        REQUIRE(who.get_moves() == 80);
        REQUIRE(who.is_mounted());
        REQUIRE(dog->bub_pos() == who.bub_pos());
        REQUIRE(g->critter_at<monster>(direct) != nullptr);
        REQUIRE(g->critter_at<monster>(direct)->type->id == mtype_id("mon_zombie"));
        capture("past");
    }
    SECTION("offset stairs") {
        const auto landing = direct + point_east;
        block(landing);
        capture("offset");
        g->vertical_move(1, false);
        REQUIRE(who.bub_pos() == bottom);
        REQUIRE(who.get_moves() == 100);
        REQUIRE(who.is_mounted());
        REQUIRE(dog->bub_pos() == who.bub_pos());
        REQUIRE(g->critter_at<monster>(landing) != nullptr);
        REQUIRE(g->critter_at<monster>(landing)->type->id == mtype_id("mon_zombie"));
        capture("declined");
    }
}

/// Compare a friendly mission dog with a real pet on the same two floors.
/// A whistle changes their attitude while the avatar is on the other floor.
auto check_dog_stairs(native_saves& saves, const dog_return& opts, monster& dog) -> void {
    auto& who = get_avatar();
    auto& here = get_map();
    const auto id = opts.keeper.getID();
    const auto whistle = itype_id("dog_whistle");
    const auto tools = who.items_with([&](const auto& it) { return it.typeId() == whistle; });
    REQUIRE(tools.size() == 1);
    who.setpos(dog.abs_pos() + tripoint_rel_ms(-1, 0, 0));
    const auto bottom = who.bub_pos();
    const auto top = bottom + tripoint_rel_ms(0, 0, 1);
    const auto docile = efftype_id("docile");
    prepare_dog_stairs(bottom, 7);
    auto* const pet = g->place_critter_at(mtype_id("mon_dog"), bottom + point_west);
    REQUIRE(pet != nullptr);
    pet->make_pet();
    pet->unique_name = "Cedar";
    const auto save = [&](const std::string& name) {
        REQUIRE(dog.mission_id == opts.job.get_id());
        REQUIRE_FALSE(dog.is_pet());
        REQUIRE(pet->is_pet());
        REQUIRE(opts.job.is_complete(id));
        REQUIRE(who.amount_of(whistle) == 1);
        disable_mapgen = false;
        saves.capture(name);
        disable_mapgen = true;
    };
    const auto signal = [&](bool on) {
        who.set_moves(100);
        avatar_action::use_item(who, tools.front());
        REQUIRE(who.get_moves() == 100);
        REQUIRE(dog.has_effect(docile) == on);
        REQUIRE(pet->has_effect(docile) == on);
    };
    reset_stair_path();
    REQUIRE(dog.bub_pos() == bottom + point_east);
    REQUIRE(dog.sees(who));
    REQUIRE(pet->sees(who));
    who.set_moves(100);
    save("stairs");
    use_stairs(top);
    REQUIRE(dog.bub_pos() == bottom + point_east);
    REQUIRE(pet->bub_pos() == bottom + point_west);
    REQUIRE_FALSE(dog.sees(who));
    REQUIRE_FALSE(pet->sees(who));
    save("up");
    signal(true);
    save("quiet");
    const auto tick = [&]() {
        calendar::turn += 1_turns;
        Pathfinding::clear_d_maps();
        g->clear_turn_los_blocker_cache();
        for (auto* const m : {&dog, pet}) {
            m->mod_moves(m->get_speed());
            for (auto n = 0; n < 8 && m->get_moves() > 0; ++n) { m->move(); }
            REQUIRE(m->get_moves() <= 0);
            REQUIRE(m->bub_pos().z() == 0);
        }
    };
    for (auto i = 0; i < 4; ++i) { tick(); }
    save("waited");
    const auto walk = [&](const point& dir) {
        for (auto i = 0; i < 5; ++i) {
            who.set_moves(100);
            REQUIRE(g->walk_move(who.bub_pos() + dir));
            tick();
        }
    };
    walk(point_east);
    save("far");
    walk(point_west);
    signal(false);
    use_stairs(bottom);
    save("down");

    // Reset the animals to their original positions before each landing test.
    dog.setpos(bottom + point_east);
    pet->setpos(bottom + point_west);
    dog.unset_dest();
    pet->unset_dest();
    for (const auto& at : here.points_in_radius(top, 1)) {
        if (at != top) { here.ter_set(at, ter_id("t_wall")); }
    }
    reset_stair_path();
    save("sealed");
    use_stairs(top);
    REQUIRE(dog.bub_pos() == bottom + point_east);
    REQUIRE(pet->bub_pos() == bottom + point_west);
    save("sealed_up");
    use_stairs(bottom);
    here.ter_set(top + point_east, ter_id("t_floor"));
    pet->setpos(top);
    reset_stair_path();
    save("occupied");
    use_stairs(top);
    REQUIRE(pet->bub_pos() == top + point_east);
    REQUIRE(dog.bub_pos() == bottom + point_east);
    save("displaced");
}


/// Look up the saved animal by UID after every map shift. The original
/// NPC stays at the shelter, including when she is outside the active map.
auto return_to_keeper(native_saves& saves, const dog_return& opts) -> void {
    auto& who = get_avatar();
    const auto home = who.abs_pos();
    const auto id = opts.keeper.getID();
    const auto start = opts.keeper.abs_pos();
    const auto whistle = itype_id("dog_whistle");
    const auto find_dog = [&]() -> monster* {
        for (auto& mon : g->all_monsters()) {
            if (mon.mission_id == opts.job.get_id()) { return &mon; }
        }
        return nullptr;
    };
    const auto isolate = [&]() {
        // Wild monsters would take precedence over following a friendly player.
        for (auto& other : g->all_monsters()) {
            if (other.mission_id != opts.job.get_id()) { g->remove_zombie(other); }
        }
    };
    const auto cache = []() {
        auto& here = get_map();
        here.invalidate_map_cache(0);
        here.build_map_cache(0, true);
        Pathfinding::clear_d_maps();
        Pathfinding::mark_dirty_z_cache();
        g->clear_turn_los_blocker_cache();
    };
    const auto save = [&](const std::string& key) {
        REQUIRE(opts.keeper.abs_pos() == start);
        disable_mapgen = false;
        saves.capture(key);
        disable_mapgen = true;
    };
    disable_mapgen = true;
    if (opts.choice == city_job::leave) {
        auto loaded = false;
        for (auto i = 1; i <= 384; ++i) {
            who.set_moves(100);
            if (!g->walk_move(who.bub_pos() + point_east)) {
                CAPTURE(i);
                FAIL("outbound path blocked");
            }
            if (!loaded && find_dog()) {
                loaded = true;
                REQUIRE(opts.job.is_complete(id));
                save("loaded");
            }
        }
        REQUIRE(loaded);
    } else {
        g->place_player_overmap(opts.job.get_target());
    }
    if (opts.choice != city_job::leave) { isolate(); }
    auto* const dog = find_dog();
    REQUIRE(dog != nullptr);
    REQUIRE(dog->friendly == -1);
    REQUIRE_FALSE(dog->has_effect(efftype_id("pet")));
    REQUIRE(opts.job.is_complete(id));
    REQUIRE_FALSE(opts.job.is_complete(who.getID()));
    save("nearby");
    if (opts.choice == city_job::leave) {
        auto unloaded = false;
        for (auto i = 1; i <= 384; ++i) {
            who.set_moves(100);
            if (!g->walk_move(who.bub_pos() + point_west)) {
                CAPTURE(i);
                FAIL("return path blocked");
            }
            if (!unloaded && !find_dog()) {
                unloaded = true;
                REQUIRE_FALSE(opts.job.is_complete(id));
                save("unloaded");
            }
        }
        REQUIRE(unloaded);
        REQUIRE(who.abs_pos() == home);
        REQUIRE(g->critter_at<npc>(who.bub_pos() + point_west) == &opts.keeper);
        REQUIRE_FALSE(opts.job.is_complete(id));
        REQUIRE(opts.job.in_progress());
        save("alone");
        g->place_player_overmap(opts.job.get_target());
        REQUIRE(find_dog() != nullptr);
        REQUIRE(opts.job.is_complete(id));
        save("back");
        return;
    }
    cache();
    if (opts.choice == city_job::stairs) {
        check_dog_stairs(saves, opts, *dog);
        return;
    }
    if (opts.choice == city_job::recall) {
        const auto docile = efftype_id("docile");
        const auto tools = who.items_with([&](const auto& it) { return it.typeId() == whistle; });
        REQUIRE(tools.size() == 1);
        const auto blow = [&]() { iuse::dog_whistle(&who, tools.front(), false, who.bub_pos()); };
        const auto before = dog->abs_pos();
        const auto move_to = [&](int dx) {
            who.setpos(before + tripoint_rel_ms(-dx, 0, 0));
            cache();
            dog->unset_dest();
        };
        move_to(2);
        REQUIRE(dog->sees(who));
        REQUIRE(dog->compute_plan().goal == dog->bub_pos());
        save("two");
        move_to(3);
        REQUIRE(dog->sees(who));
        REQUIRE(dog->compute_plan().goal == who.bub_pos());
        save("three");
        const auto wall = who.bub_pos() + point_east;
        get_map().ter_set(wall, ter_id("t_wall"));
        cache();
        REQUIRE_FALSE(dog->sees(who));
        REQUIRE(dog->compute_plan().goal == dog->bub_pos());
        REQUIRE(opts.job.is_complete(id));
        who.set_underwater(true);
        blow();
        REQUIRE_FALSE(dog->has_effect(docile));
        who.set_underwater(false);
        blow();
        REQUIRE(dog->has_effect(docile));
        REQUIRE(dog->abs_pos() == before);
        REQUIRE(who.amount_of(whistle) == 1);
        save("docile");
        get_map().ter_set(wall, ter_id("t_floor"));
        cache();
        REQUIRE(dog->compute_plan().goal == who.bub_pos());
        blow();
        REQUIRE_FALSE(dog->has_effect(docile));
        REQUIRE(dog->abs_pos() == before);
        save("alert");
        return;
    }
    const auto tick = [&]() {
        isolate();
        auto* const pet = find_dog();
        REQUIRE(pet != nullptr);
        calendar::turn += 1_turns;
        Pathfinding::clear_d_maps();
        g->clear_turn_los_blocker_cache();
        pet->mod_moves(pet->get_speed());
        for (auto action = 0; pet->get_moves() > 0 && action < 8; ++action) { pet->move(); }
        REQUIRE(pet->get_moves() <= 0);
    };
    REQUIRE(dog->sees(who));
    dog->unset_dest();
    REQUIRE(dog->compute_plan().goal == who.bub_pos());
    for (auto i = 0; i < 60 && rl_dist(dog->bub_pos(), who.bub_pos()) > 2; ++i) { tick(); }
    REQUIRE(rl_dist(dog->bub_pos(), who.bub_pos()) <= 2);
    save("following");
    for (auto i = 1; i <= 384; ++i) {
        who.set_moves(100);
        CAPTURE(i, who.abs_pos());
        if (!g->walk_move(who.bub_pos() + point_west)) { FAIL("escort route blocked"); }
        tick();
        if (i == 72 || i == 192 || i == 312) { save("west_" + std::to_string(i)); }
    }
    REQUIRE(who.abs_pos() == home);
    REQUIRE(g->critter_at<npc>(who.bub_pos() + point_west) == &opts.keeper);
    REQUIRE(find_dog() != nullptr);
    REQUIRE(opts.job.is_complete(id));
    save("home");
    report_animal(opts.keeper);
    REQUIRE(who.get_completed_missions().size() == 1);
    REQUIRE(find_dog() != nullptr);
    REQUIRE(who.amount_of(whistle) == 1);
    save("reported");
}


auto capture_city_job(
    native_saves& saves, city_job choice, std::optional<int> visit_day = std::nullopt) -> void {
    const auto mother = choice == city_job::mother;
    saves.prepare("CRT City");
    disable_mapgen = false;
    const auto start = calendar::start_of_cataclysm + 12_hours;
    set_time(visit_day ? start : start + 91_days);
    if (visit_day) {
        REQUIRE(mother);
        // A normal character save leaves the existing world options on disk.
        REQUIRE(g->get_active_world()->info->save());
    }
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto origin = who.abs_omt_pos();
    const auto near = origin + tripoint_rel_omt(5, 0, 0);
    const auto center = origin + tripoint_rel_omt(13, 0, 0);
    const auto edge = center + tripoint_rel_omt(3, 0, 0);
    auto& om = ACTIVE_OVERMAP_BUFFER;
    auto& local = om.get(point_abs_om(0, 0));
    local.clear_cities();
    local.cities.emplace_back(point_om_omt(near.x(), near.y()), 1);
    local.cities.emplace_back(point_om_omt(center.x(), center.y()), 3);
    for (auto y = -3; y <= 3; ++y) {
        for (auto x = -3; x <= 3; ++x) {
            om.ter_set(center + tripoint_rel_omt(x, y, 0), oter_id("field"));
        }
    }
    const auto house = oter_id("house_01_north");
    om.ter_set(near, house);
    om.ter_set(edge + tripoint_rel_omt(1, 0, 0), house);
    const auto nearest = om.closest_city(who.abs_sm_pos());
    REQUIRE(nearest);
    REQUIRE(project_to<coords::omt>(nearest.abs_sm_pos) == center);
    REQUIRE(nearest.get_distance_from_bounds() == -10);
    REQUIRE(mission_util::random_house_in_closest_city(om) == center);
    om.ter_set(edge, house);
    store_forest_path(origin, edge);
    const auto journey =
        choice == city_job::escort || choice == city_job::leave || choice == city_job::recall
        || choice == city_job::stairs;
    if (journey) { prepare_return_path(origin, edge); }
    om.ter_set(near, house);
    REQUIRE(mission_util::random_house_in_closest_city(om) == edge);
    const auto id = get_map().place_npc(
        who.bub_pos() + point_west, string_id<npc_template>("NPC_evac_shelter_survivor"));
    g->load_npcs();
    auto* const keeper = g->find_npc(id);
    REQUIRE(keeper != nullptr);
    keeper->name = "CRT Keeper";
    auto& chat = keeper->chatbin;
    chat.missions.clear();
    chat.missions_assigned.clear();
    const auto task = mission_type_id(mother ? "MISSION_KILL_ZOMBIE_MOM" : "MISSION_RESCUE_DOG");
    auto* const job = mission::reserve_new(task, id);
    REQUIRE(job != nullptr);
    keeper->add_new_mission(job);
    chat.mission_selected = job;
    const auto whistle = itype_id("dog_whistle");
    REQUIRE(who.amount_of(whistle) == 0);
    auto& kills = g->get_kill_tracker();
    kills.clear();
    saves.capture("offer");
    talk_function::assign_mission(*keeper);
    who.set_active_mission(*job);
    REQUIRE(job->get_target() == edge);
    REQUIRE(who.amount_of(whistle) == (mother ? 0 : 1));
    REQUIRE_FALSE(job->is_complete(id));
    saves.capture("assigned");
    if (visit_day) {
        set_time(start + time_duration::from_days(*visit_day));
        saves.capture("waiting");
    }
    if (journey) {
        return_to_keeper(saves, {.choice = choice, .keeper = *keeper, .job = *job});
        return;
    }
    disable_mapgen = true;
    g->place_player_overmap(edge);
    disable_mapgen = false;
    keeper->setpos(who.bub_pos() + point_west);
    g->load_npcs();
    REQUIRE(g->critter_at<npc>(who.bub_pos() + point_west) == keeper);
    const auto at = who.bub_pos() + point(12, 12);
    auto* const target = g->critter_at<monster>(at);
    REQUIRE(target != nullptr);
    REQUIRE(target->mission_id == job->get_id());
    REQUIRE(target->friendly == (mother ? 0 : -1));
    REQUIRE_FALSE(target->has_effect(efftype_id("pet")));
    const auto species = target->type->id;
    if (mother) {
        REQUIRE_FALSE(target->unique_name.empty());
        REQUIRE(target->unique_name != "NONE");
    } else {
        REQUIRE(species == mtype_id("mon_dog"));
    }
    REQUIRE(job->is_complete(id) == !mother);
    saves.capture("nearby");
    if (visit_day) {
        const auto due = target->get_upgrade_time();
        const auto name = target->unique_name;
        if (*visit_day == 0) { REQUIRE(species == mtype_id("mon_zombie")); }
        if (get_option<float>("MONSTER_UPGRADE_FACTOR") == 0.0f) {
            REQUIRE(species == mtype_id("mon_zombie"));
            REQUIRE(due == -1);
        }
        disable_mapgen = true;
        g->place_player_overmap(origin);
        g->place_player_overmap(edge);
        disable_mapgen = false;
        auto* const reentered = g->critter_at<monster>(who.bub_pos() + point(12, 12));
        REQUIRE(reentered != nullptr);
        REQUIRE(reentered->mission_id == job->get_id());
        REQUIRE(reentered->type->id == species);
        REQUIRE(reentered->unique_name == name);
        REQUIRE(reentered->get_upgrade_time() == due);
        saves.capture("reloaded");
        clear_npcs();
        return;
    }

    // Neither a matching name nor a matching species grants the mission UID.
    auto& other = spawn_test_monster(species.str(), who.bub_pos() + point_east);
    other.unique_name = target->unique_name;
    REQUIRE(other.mission_id == -1);
    other.die(&who);
    g->cleanup_dead();
    REQUIRE(kills.kill_count(species) == 1);
    REQUIRE(job->in_progress());
    REQUIRE(job->is_complete(id) == !mother);
    REQUIRE(job->get_target() == edge);
    saves.capture("decoy");
    if (choice != city_job::rescue) {
        target->die(&who);
        g->cleanup_dead();
        REQUIRE(kills.kill_count(species) == 2);
        if (!mother) {
            REQUIRE(job->has_failed());
            REQUIRE(who.get_failed_missions().size() == 1);
            REQUIRE(who.get_active_missions().empty());
            REQUIRE(who.get_completed_missions().empty());
            REQUIRE(who.amount_of(whistle) == 1);
            saves.capture("lost");
            return;
        }
        REQUIRE(job->get_target() == keeper->abs_omt_pos());
        REQUIRE(job->get_target() != edge);
        REQUIRE(job->is_complete(id));
        saves.capture("slain");
    }
    report_animal(*keeper);
    REQUIRE(who.amount_of(whistle) == (mother ? 0 : 1));
    if (!mother) { REQUIRE(g->critter_at<monster>(at) == target); }
    REQUIRE(who.get_completed_missions().size() == 1);
    REQUIRE(who.get_failed_missions().empty());
    saves.capture("reported");
}

/// Verify the whistle, city edge and live marked dog after reporting it.
TEST_CASE_METHOD(native_saves, "rusty_twilight_city_dog_saves", "[.][crt_native_dog_area]") {
    capture_city_job(*this, city_job::rescue);
}

/// Only the marked dog's death triggers failure. The whistle is retained.
TEST_CASE_METHOD(native_saves, "rusty_twilight_lost_dog_saves", "[.][crt_native_dog_loss]") {
    capture_city_job(*this, city_job::loss);
}

/// A second zombie carries the same name. Only the marked one advances the hunt.
TEST_CASE_METHOD(native_saves, "rusty_twilight_mother_saves", "[.][crt_native_mother]") {
    capture_city_job(*this, city_job::mother);
}

/// Follow the unmodified rescue dog's movement across the full route.
TEST_CASE_METHOD(native_saves, "rusty_twilight_dog_return", "[.][crt_native_dog_return]") {
    capture_city_job(*this, city_job::escort);
}

/// Isolate the follow threshold, visibility and both whistle transitions.
TEST_CASE_METHOD(native_saves, "rusty_twilight_dog_whistle", "[.][crt_native_dog_whistle]") {
    capture_city_job(*this, city_job::recall);
}

/// Walk one and then two tiles away from each landing with a held lead.
/// Letting go or walling off the stairs must leave the dog on its original floor.
TEST_CASE_METHOD(native_saves, "rusty_twilight_led_stairs", "[.][crt_native_led_stairs]") {
    prepare("CRT Led", point(10, 10));
    auto& who = get_avatar();
    auto& here = get_map();
    const auto bottom = who.bub_pos();
    const auto top = bottom + tripoint_rel_ms(0, 0, 1);
    prepare_dog_stairs(bottom, 8);
    reset_stair_path();
    auto* const dog = g->place_critter_at(mtype_id("mon_dog"), bottom + point_east);
    REQUIRE(dog != nullptr);
    dog->make_pet();
    dog->unique_name = "Cedar";
    const auto led = efftype_id("led_by_leash");
    const auto leash = efftype_id("leashed");
    dog->set_tied_item(item::spawn("rope_6"));
    dog->add_effect(leash, 1_turns);
    dog->get_effect(leash).set_permanent();
    monexamine::start_leading(*dog);
    const auto save = [&](const std::string& stage, int floor, bool leading = true) {
        REQUIRE(dog->bub_pos().z() == floor);
        REQUIRE(dog->has_effect(led) == leading);
        REQUIRE(dog->has_effect(leash));
        REQUIRE(dog->get_tied_item() != nullptr);
        REQUIRE(dog->get_tied_item()->typeId() == itype_id("rope_6"));
        disable_mapgen = false;
        capture(stage);
        disable_mapgen = true;
    };
    const auto tick = [&]() {
        // Isolate idle stumbling from map generation and prior saves.
        const auto roll = rng_scope{42};
        calendar::turn += 1_turns;
        Pathfinding::clear_d_maps();
        g->clear_turn_los_blocker_cache();
        dog->mod_moves(dog->get_speed());
        for (auto i = 0; i < 8 && dog->get_moves() > 0; ++i) { dog->move(); }
        REQUIRE(dog->get_moves() <= 0);
    };
    const auto walk = [&]() {
        who.set_moves(100);
        REQUIRE(g->walk_move(who.bub_pos() + point_west));
        tick();
    };
    const auto place = [&](const tripoint_bub_ms& landing, const point& offset) {
        who.setpos(landing);
        dog->setpos(landing + offset);
        dog->unset_dest();
        dog->set_moves(0);
        who.set_moves(100);
        reset_stair_path();
    };
    place(bottom, point_east);
    save("start", 0);
    use_stairs(top);
    save("up", 0);
    for (auto i = 0; i < 4; ++i) { tick(); }
    save("waited", 0);
    walk();
    save("one", 0);
    for (auto i = 0; i < 4; ++i) { tick(); }
    save("paused", 0);
    walk();
    save("two", 1);
    walk();
    save("beside", 1);

    place(top, point_east);
    save("summit", 1);
    use_stairs(bottom);
    save("down", 1);
    walk();
    save("reverse_one", 1);
    walk();
    save("reverse_two", 0);

    place(bottom, point_east);
    monexamine::stop_leading(*dog);
    save("loose", 0, false);
    use_stairs(top);
    walk();
    walk();
    for (auto i = 0; i < 4; ++i) { tick(); }
    save("below", 0, false);

    place(top, point(2, 0));
    monexamine::start_leading(*dog);
    for (const auto& p : here.points_in_radius(top, 1)) {
        if (p != top) { here.ter_set(p, ter_id("t_wall")); }
    }
    reset_stair_path();
    save("blocked", 1);
    use_stairs(bottom);
    walk();
    walk();
    for (auto i = 0; i < 4; ++i) { tick(); }
    REQUIRE(dog->bub_pos() == top + point(2, 0));
    save("behind", 1);
}

/// Use real stairs with a rescue dog and a pet, then repeat with a
/// walled landing to distinguish player movement from follower placement.
TEST_CASE_METHOD(native_saves, "rusty_twilight_dog_stairs", "[.][crt_native_dog_stairs]") {
    capture_city_job(*this, city_job::stairs);
}

/// Walk without advancing the dog to isolate map activation and unloading.
TEST_CASE_METHOD(native_saves, "rusty_twilight_dog_alone", "[.][crt_native_dog_alone]") {
    capture_city_job(*this, city_job::leave);
}

/// Open the saved target on the day of acceptance, before any evolution is due.
TEST_CASE_METHOD(native_saves, "rusty_twilight_age_fresh", "[.][crt_native_age_fresh]") {
    capture_city_job(*this, city_job::mother, 0);
}

/// Revisit a 91-day-old spawn and keep its sampled next upgrade date.
TEST_CASE_METHOD(native_saves, "rusty_twilight_age_aged", "[.][crt_native_age_aged]") {
    capture_city_job(*this, city_job::mother, 91);
}

/// Check that a late activation preserves the name and mission UID through upgrades.
TEST_CASE_METHOD(native_saves, "rusty_twilight_age_year", "[.][crt_native_age_year]") {
    capture_city_job(*this, city_job::mother, 365);
}

/// The zero-factor control must stay at its original type and have no upgrade date.
TEST_CASE_METHOD(native_saves, "rusty_twilight_age_paused", "[.][crt_native_age_paused]") {
    const auto disabled = override_option("MONSTER_UPGRADE_FACTOR", "0");
    capture_city_job(*this, city_job::mother, 365);
}

} // namespace
