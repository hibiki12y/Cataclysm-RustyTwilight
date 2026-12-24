#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "activity_handlers.h"
#    include "avatar.h"
#    include "avatar_functions.h"
#    include "calendar.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "player_activity.h"
#    include "skill.h"
#    include "type_id.h"
#    include "vehicle/veh_type.h"
#    include "vehicle/vehicle.h"
#    include "vehicle/vehicle_part.h"
#    include "weather/weather.h"

#    include <algorithm>
#    include <array>
#    include <iostream>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

struct rig {
    vehicle* veh = nullptr;
    int engine = -1;
};

auto build(
    const tripoint_bub_ms& base, const std::string& name, const std::string& engine,
    const std::string& fuel) -> rig {
    auto& here = get_map();
    auto* const v = here.add_vehicle(vproto_id("none"), base, 0_degrees, 0, 0, false);
    REQUIRE(v != nullptr);
    v->name = name;
    const auto add = [&](const int x, const std::string& id) -> int {
        const auto mount = tripoint_mnt_veh(x, 0, 0);
        REQUIRE(v->install_part(mount, vpart_id("frame_vertical"), true) >= 0);
        const auto part = v->install_part(mount, vpart_id(id), true);
        REQUIRE(part >= 0);
        return part;
    };
    const auto motor = add(0, engine);
    REQUIRE(v->install_part(tripoint_mnt_veh(0, 0, 0), vpart_id("alternator_car"), true) >= 0);
    const auto battery = add(1, "storage_battery");
    const auto tank = add(2, "tank_medium");
    here.add_vehicle_to_cache(v);
    v->part(battery).ammo_set(itype_id("battery"), 5000);
    v->part(tank).ammo_set(itype_id(fuel), 5000);
    REQUIRE(v->engines.size() == 1);
    return {.veh = v, .engine = motor};
}

/// Read what a fault changes: whether the engine starts, how long the start takes, the power
/// and the fuel use of the running engine and whether the alternator turns.
auto measure(const std::string& label, const rig& r, const std::string& fuel) -> void {
    auto& who = get_avatar();
    auto& v = *r.veh;
    const auto roll = rng_scope{2654435761U};
    v.part(r.engine).enabled = true;
    v.engine_on = false;
    who.cancel_activity();
    v.start_engines(false, false);
    const auto start_moves =
        who.activity && !who.activity->is_null() ? who.activity->moves_total : -1;
    who.cancel_activity();
    const auto starts = v.start_engine(0);
    const auto& faults = v.part_base(r.engine).faults;
    const auto blocked = std::ranges::any_of(
        std::array{"fault_engine_immobiliser", "fault_engine_pump_fuel", "fault_engine_pump_diesel",
                   "fault_engine_starter"},
        [&](const char* id) { return faults.contains(fault_id(id)); });
    CHECK(starts != blocked);
    v.engine_on = true;
    std::cout << "engine " << label << " | starts " << starts << " start_moves " << start_moves
              << " power_w " << v.total_power_w(false, false) << " safe_power_w "
              << v.total_power_w(false, true) << " consumption "
              << v.basic_consumption(itype_id(fuel)) << " alternator "
              << (v.alternators.empty() ? false : v.is_alternator_on(0)) << " fuel_usage "
              << v.fuel_usage()[itype_id(fuel)] << "\n";
    v.engine_on = false;
}

/// Put each engine fault of BN on a gasoline or diesel engine alone and measure its effect at
/// two temperatures. Save two cars with different faults, mend every fault with the production
/// menu and activity, and save again.
TEST_CASE_METHOD(native_saves, "rusty_twilight_engine_faults", "[.][crt_native_engine_faults]") {
    prepare("CRT Mechanic", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    for (auto x = 5; x <= 14; ++x) {
        for (auto y = -5; y <= 8; ++y) {
            const auto p = origin + point(x, y);
            here.ter_set(p, ter_id("t_dirt"));
            here.furn_set(p, furn_id("f_null"));
            here.i_clear(p);
        }
    }
    const auto gas = build(origin + point(7, 0), "CRT Gas Cart", "engine_inline4", "gasoline");
    const auto diesel =
        build(origin + point(7, 4), "CRT Diesel Cart", "diesel_engine_i6", "diesel");
    const auto set_weather = [](const units::temperature t) {
        get_weather().temperature = t;
        get_weather().clear_temp_cache();
    };
    const auto rigs = std::
        array{std::pair{gas, std::string("gasoline")}, std::pair{diesel, std::string("diesel")}};
    for (const auto& [r, fuel] : rigs) {
        auto& base = r.veh->part_base(r.engine);
        std::cout << "engine " << fuel << " item " << base.typeId().str() << " potential";
        for (const auto& f : base.faults_potential()) { std::cout << " " << f.str(); }
        std::cout << "\n";
        for (const auto temp : {20, 0, -20}) {
            set_weather(units::from_celsius(temp));
            const auto at = fuel + " " + std::to_string(temp) + "C ";
            base.faults.clear();
            measure(at + "none", r, fuel);
            for (const auto& f : base.faults_potential()) {
                base.faults = {f};
                measure(at + f.str(), r, fuel);
            }
        }
        base.faults.clear();
    }
    set_weather(20_c);
    auto& gas_base = gas.veh->part_base(gas.engine);
    auto& diesel_base = diesel.veh->part_base(diesel.engine);
    for (const auto* id :
         {"fault_engine_belt_drive", "fault_engine_filter_air", "fault_engine_filter_fuel",
          "fault_engine_pump_fuel"}) {
        REQUIRE(gas.veh->part(gas.engine).fault_set(fault_id(id)));
    }
    for (const auto* id :
         {"fault_engine_glow_plug", "fault_engine_immobiliser", "fault_engine_pump_diesel",
          "fault_engine_pump_water", "fault_engine_starter"}) {
        REQUIRE(diesel.veh->part(diesel.engine).fault_set(fault_id(id)));
    }
    gas.veh->engine_on = false;
    diesel.veh->engine_on = false;
    who.cancel_activity();
    capture("faults");

    // Without tools, parts and skill the production menu starts nothing.
    who.cancel_activity();
    avatar_funcs::mend_item(who, gas_base, false);
    CHECK((!who.activity || who.activity->is_null()));
    CHECK(gas_base.faults.size() == 4);

    for (const auto* skill : {"mechanics", "electronics"}) {
        who.set_skill_level(skill_id(skill), 10);
    }
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    who.i_add(item::spawn("toolbox")).ammo_set(itype_id("battery"));
    const auto supplies = std::array{
        "wrench",     "screwdriver",   "drivebelt", "glowplug",    "pump_complex",
        "filter_air", "filter_liquid", "well_pump", "motor_small", "pliers"};
    for (const auto* id : supplies) { here.add_item(origin, item::spawn(id)); }
    who.i_add(item::spawn("small_repairkit"));
    for (const auto* id : {"well_pump", "screwdriver_set", "toolset"}) {
        here.add_item(origin, item::spawn(id));
    }
    const auto mend_all = [&](item& base) {
        while (!base.faults.empty()) {
            const auto fault = *base.faults.begin();
            who.invalidate_crafting_inventory();
            who.cancel_activity();
            avatar_funcs::mend_item(who, base, false);
            if (!who.activity || who.activity->is_null()) {
                std::cout << "mend " << fault.str() << " | refused\n";
                FAIL_CHECK("BN refused to mend " << fault.str());
                base.faults.erase(fault);
                continue;
            }
            const auto moves = who.activity->moves_total;
            const auto name = who.activity->name;
            activity_handlers::mend_item_finish(&*who.activity, who.as_player());
            std::cout << "mend " << name << " | moves " << moves << " left " << base.faults.size()
                      << "\n";
        }
    };
    mend_all(gas_base);
    CHECK(gas_base.faults.empty());
    CHECK(diesel_base.faults.size() == 5);
    capture("gas_mended");
    mend_all(diesel_base);
    CHECK(diesel_base.faults.empty());
    for (const auto* id : supplies) {
        std::cout << "mend left " << id << " " << who.crafting_inventory().amount_of(itype_id(id))
                  << "\n";
    }
    capture("mended");
}

} // namespace
#endif
