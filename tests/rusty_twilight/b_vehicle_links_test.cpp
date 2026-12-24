#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../player_helpers.h"
#    include "avatar.h"
#    include "clzones.h"
#    include "faction.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "npc.h"
#    include "type_id.h"
#    include "vehicle/veh_type.h"
#    include "vehicle/vehicle.h"
#    include "vehicle/vehicle_part.h"
#    include "vehicle/vpart_position.h"
#    include "vehicle/vpart_range.h"

#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto describe(const std::string& what, vehicle& v) -> void {
    auto line =
        what + " '" + v.name + "' parts " + std::to_string(v.get_points().size()) + " tiles; ";
    for (const auto& vp : v.get_all_parts()) {
        const auto& part = vp.part();
        if (part.removed) { continue; }
        line += part.info().get_id().str() + "@" + std::to_string(part.mount.x()) + ","
              + std::to_string(part.mount.y());
        if (part.has_flag(vehicle_part::carried_flag)) { line += "[carried]"; }
        if (part.has_flag(vehicle_part::carrying_flag)) { line += "[carrying]"; }
        if (!part.carry_names.empty()) { line += "[" + part.carry_names.top() + "]"; }
        for (const auto* const it : part.get_items()) { line += "{" + it->typeId().str() + "}"; }
        line += " ";
    }
    WARN(line);
}

auto clear_yard(const tripoint_bub_ms& from, const tripoint_bub_ms& to) -> void {
    auto& here = get_map();
    for (const auto& p : here.points_in_rectangle(from, to)) {
        here.i_clear(p);
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
    }
}

/// Save a bicycle on a bike rack, two towed cars, a ringing alarm, a crew
/// assignment, a passenger, a vehicle loot zone and a summoned vehicle. Then
/// undo each link so that the restored state can be compared.
TEST_CASE_METHOD(native_saves, "rusty_twilight_vehicle_links", "[.][crt_native_vehicle_links]") {
    prepare("CRT Hauler", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    zone_manager::reset_manager();
    const auto forget = on_out_of_scope([]() { zone_manager::reset_manager(); });
    auto& here = get_map();
    auto& who = get_avatar();
    const auto roll = rng_scope{2654435761U};
    const auto origin = who.bub_pos();
    clear_yard(origin + point(6, -20), origin + point(40, 24));

    // Carrier: a row of three frames with bike racks, and a bicycle beside it.
    const auto rack_at = origin + point(10, 0);
    auto* const carrier = here.add_vehicle(vproto_id("none"), rack_at, 0_degrees, 0, 0, false);
    REQUIRE(carrier != nullptr);
    carrier->name = "Carrier";
    auto racks = std::vector<int>();
    for (auto y = 0; y < 3; ++y) {
        const auto mount = tripoint_mnt_veh(0, y, 0);
        REQUIRE(carrier->install_part(mount, vpart_id("frame_vertical"), true) >= 0);
        const auto rack = carrier->install_part(mount, vpart_id("bike_rack"), true);
        REQUIRE(rack >= 0);
        racks.push_back(rack);
    }
    here.add_vehicle_to_cache(carrier);
    auto* const bike =
        here.add_vehicle(vproto_id("bicycle"), rack_at + point(-1, 1), 90_degrees, 0, 0, false);
    REQUIRE(bike != nullptr);
    bike->name = "Racked bicycle";
    for (const auto& vp : bike->get_all_parts()) {
        if (vp.info().has_flag("CARGO")) {
            vp.part().add_item(item::spawn("rock"));
            break;
        }
    }
    for (const auto& p : bike->get_points()) { WARN("bike tile " << p); }
    describe("bike before", *bike);
    describe("carrier before", *carrier);
    capture("rack_before");
    REQUIRE(carrier->try_to_rack_nearby_vehicle({racks}));
    describe("carrier loaded", *carrier);

    // Two cars joined by a heavy duty tow cable.
    auto* const tower =
        here.add_vehicle(vproto_id("car"), origin + point(24, -12), 0_degrees, 100, 0, false);
    auto* const towed =
        here.add_vehicle(vproto_id("car"), origin + point(14, -12), 0_degrees, 100, 0, false);
    REQUIRE(tower != nullptr);
    REQUIRE(towed != nullptr);
    tower->name = "Tow truck";
    towed->name = "Towed car";
    const auto cable = item::spawn("hd_tow_cable");
    const auto hook = [&](vehicle& v) {
        const auto mount = tripoint_mnt_veh(0, 0, 0);
        v.install_part(
            mount, vehicle_part(vpart_id("hd_tow_cable"), mount, item::spawn(*cable), &v));
    };
    hook(*tower);
    hook(*towed);
    REQUIRE(tower->tow_data.set_towing(tower, towed));
    WARN("tow part tower " << tower->get_tow_part() << " at "
                           << tower->abs_part_location(tower->get_tow_part()) << " towed at "
                           << towed->abs_part_location(towed->get_tow_part()));

    // A car with a ringing alarm, a crewed seat, a passenger and a loot zone.
    auto* const car =
        here.add_vehicle(vproto_id("car"), origin + point(24, 12), 0_degrees, 100, 0, false);
    REQUIRE(car != nullptr);
    car->name = "Alarmed car";
    auto controls = tripoint_mnt_veh();
    for (const auto& vp : car->get_all_parts()) {
        if (vp.info().has_flag("CONTROLS")) { controls = vp.mount(); }
    }
    REQUIRE(car->install_part(controls, vpart_id("vehicle_alarm"), true) >= 0);
    car->is_alarm_on = true;
    REQUIRE(car->has_security_working());
    auto& crew = spawn_npc(origin + point(3, 0), "test_talker");
    auto seats = std::vector<int>();
    for (const auto& vp : car->get_all_parts()) {
        if (vp.info().has_flag("SEAT")) { seats.push_back(static_cast<int>(vp.part_index())); }
    }
    REQUIRE(seats.size() >= 2);
    auto& seat = car->part(seats[1]);
    crew.set_fac(faction_id("your_followers"));
    crew.set_attitude(NPCATT_FOLLOW);
    REQUIRE(seat.set_crew(crew));
    WARN("crew " << crew.getID().get_value() << " on seat mount " << seat.mount.x() << ","
                 << seat.mount.y());
    auto& rider = spawn_npc(origin + point(3, 2), "test_talker");
    const auto seat_pos = car->bub_part_location(seat);
    rider.setpos(seat_pos);
    here.board_vehicle(seat_pos, &rider);
    WARN("passenger " << rider.getID().get_value() << " in_vehicle " << rider.in_vehicle);
    const auto cargo = here.veh_at(seat_pos + point(-2, 0)).part_with_feature("CARGO", false);
    auto zone_mount = tripoint_mnt_veh();
    for (const auto& vp : car->get_all_parts()) {
        if (vp.info().has_flag("CARGO")) { zone_mount = vp.mount(); }
    }
    static_cast<void>(cargo);
    {
        auto& manager = zone_manager::get_manager();
        const auto spot = car->abs_part_location(car->parts_at_relative(zone_mount, true).front());
        auto bound = zone_data(
            "Trunk", zone_type_id("LOOT_FOOD"), faction_id("your_followers"), false, true, spot,
            spot);
        bound.set_dimension(here.get_bound_dimension());
        manager.create_vehicle_loot_zone(*car, zone_mount, bound);
        WARN("zone on mount " << zone_mount.x() << "," << zone_mount.y() << " abs " << spot);
    }

    // A summoned bicycle with ten turns left.
    auto* const summoned =
        here.add_vehicle(vproto_id("bicycle"), origin + point(12, 12), 0_degrees, 0, 0, false);
    REQUIRE(summoned != nullptr);
    summoned->name = "Summoned bicycle";
    summoned->summon_time_limit = 10_turns;
    here.build_map_cache(0);
    capture("links");

    // Alarm: each call has a 1 in 4 chance to sound and it stays on.
    for (auto n = 0; n < 20; ++n) { car->alarm(); }
    CHECK(car->is_alarm_on);
    WARN("alarm after 20 calls " << car->is_alarm_on);

    auto calls = 0;
    auto gone = false;
    while (!gone && calls < 40) {
        ++calls;
        calendar::turn += 1_turns;
        gone = summoned->decrement_summon_timer();
        if (!gone && calls == 4) {
            WARN("summon limit after 4 calls " << to_turns<int>(*summoned->summon_time_limit));
            capture("summon_4");
        }
    }
    CHECK(calls == 11);
    WARN("summoned vehicle gone on call " << calls);

    // Unload the rack.
    auto carried = std::vector<int>();
    for (const auto& vp : carrier->get_all_parts()) {
        if (vp.part().has_flag(vehicle_part::carried_flag)) {
            carried.push_back(static_cast<int>(vp.part_index()));
        }
    }
    REQUIRE(!carried.empty());
    REQUIRE(carrier->remove_carried_vehicle(carried));
    // The rack menu clears the carrying flag after this call.
    for (const auto rack : racks) { carrier->part(rack).remove_flag(vehicle_part::carrying_flag); }
    carrier->part_removal_cleanup();
    for (const auto& w : here.get_vehicles()) {
        if (w.v != tower && w.v != towed && w.v != car) { describe("after unload", *w.v); }
    }
    capture("rack_unloaded");

    // Removing the tow link drops one cable at each end that asked for it.
    tower->invalidate_towing(true);
    CHECK_FALSE(tower->is_towing());
    CHECK_FALSE(towed->is_towed());
    for (auto* const v : {tower, towed}) {
        for (const auto& p : here.points_in_radius(v->bub_ms_location(), 6)) {
            for (const auto* const it : here.i_at(p)) {
                if (it->typeId() == itype_id("hd_tow_cable")) {
                    WARN("dropped cable near " << v->name << " at " << p);
                }
            }
        }
    }
    capture("tow_released");
}

} // namespace
#endif
