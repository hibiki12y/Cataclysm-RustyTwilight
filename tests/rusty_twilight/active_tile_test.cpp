#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "active_tile_data.h"
#    include "active_tile_data_def.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "distribution_grid.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "native_saves.h"
#    include "type_id.h"
#    include "vehicle/vehicle.h"
#    include "vehicle/vehicle_part.h"
#    include "weather/weather.h"

#    include <string>
#    include <utility>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// A grid with a battery, a solar panel, a lamp that last updated an hour ago, a cable to a
/// parked car, a linked power portal and three jump pads of the Jump Pad mod. Save it, let BN
/// update the grid once, and save again. Run this test with --mods=jump_pad.
TEST_CASE_METHOD(native_saves, "rusty_twilight_active_tiles", "[.][crt_native_active_tiles]") {
    prepare("CRT Grid");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    get_weather().weather_override = weather_type_id("clear");
    get_weather().set_nextweather(calendar::turn);
    auto& here = get_map();
    const auto at = get_avatar().bub_pos();
    REQUIRE(furn_str_id("f_jumppad").is_valid());

    // All devices go into one overmap tile, so that they share one grid, and outside the room.
    const auto abs_at = map_local_to_abs(here, at);
    const auto corner =
        abs_to_map_local(here, project_to<coords::ms>(project_to<coords::omt>(abs_at)));
    const auto local = abs_at - project_to<coords::ms>(project_to<coords::omt>(abs_at));
    const auto row = local.y() < 12 ? 20 : 2;
    const auto device = [&](const int n, const std::string& id) {
        const auto p = corner + point(2 + 2 * n, row);
        REQUIRE(std::abs((p - at).y()) > 4);
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id(id));
        return p;
    };
    const auto battery = device(0, "f_battery");
    const auto solar = device(1, "f_solar_unit");
    const auto lamp = device(2, "f_floor_lamp_on");
    const auto connector = device(3, "f_cable_connector");
    const auto portal = device(4, "f_power_portal_linked");
    const auto fresh_pad = device(5, "f_jumppad");
    const auto running_pad = device(6, "f_jumppad");
    const auto late_pad = device(7, "f_jumppad");
    const auto to_abs = [&](const tripoint_bub_ms& p) { return map_local_to_abs(here, p); };

    auto* const cell = active_tiles::furn_at<battery_tile>(to_abs(battery));
    REQUIRE(cell != nullptr);
    cell->mod_resource(100);
    REQUIRE(cell->stored == 100);

    const auto park = corner + point(8, row == 20 ? 15 : 7);
    for (const auto& p : here.points_in_radius(park, 3)) { here.ter_set(p, ter_id("t_dirt")); }
    auto* const car = here.add_vehicle(vproto_id("car"), park, 0_degrees, 50, 0, false);
    REQUIRE(car != nullptr);
    here.add_vehicle_to_cache(car);
    auto* const socket = active_tiles::furn_at<vehicle_connector_tile>(to_abs(connector));
    REQUIRE(socket != nullptr);
    {
        const auto mount = tripoint_mnt_veh::zero();
        auto cable =
            vehicle_part(vpart_id("jumper_cable"), mount, item::spawn("jumper_cable"), car);
        cable.target.first = to_abs(connector);
        cable.target.second = to_abs(connector);
        cable.set_flag(vehicle_part::targets_grid);
        socket->connected_vehicles.emplace_back(car->abs_ms_location());
        REQUIRE(car->install_part(mount, std::move(cable)) >= 0);
    }

    auto* const link = active_tiles::furn_at<grid_link_tile>(to_abs(portal));
    REQUIRE(link != nullptr);
    link->linked = true;
    link->paused = false;
    link->target_pos = to_abs(portal) + point(2400, 0);

    for (const auto& p : {running_pad, late_pad}) {
        auto* const pad = active_tiles::furn_at<countdown_tile>(to_abs(p));
        REQUIRE(pad != nullptr);
        pad->ticks = 3;
    }
    const auto devices =
        {battery, solar, lamp, connector, portal, fresh_pad, running_pad, late_pad};
    for (const auto& p : devices) {
        auto* const tile = active_tiles::furn_at<active_tile_data>(to_abs(p));
        REQUIRE(tile != nullptr);
        tile->set_last_updated(
            calendar::turn
            - (p == lamp ? 1_hours
               : p == late_pad
                   ? 10_turns
                   : 1_turns));
    }

    const auto report = [&](const std::string& stage) {
        WARN(
            stage << " turn " << to_turn<int>(calendar::turn) << " weather "
                  << get_weather().weather_id.str() << " battery " << cell->stored << " grid "
                  << get_distribution_grid_tracker().grid_at(to_abs(battery)).get_resource()
                  << " grid without car "
                  << get_distribution_grid_tracker().grid_at(to_abs(battery)).get_resource(false)
                  << " car battery charge " << car->fuel_left(itype_id("battery")));
        const auto names = std::vector<std::pair<std::string, tripoint_bub_ms>>{
            {"battery", battery},     {"solar", solar},   {"lamp", lamp},
            {"connector", connector}, {"portal", portal}, {"fresh", fresh_pad},
            {"running", running_pad}, {"late", late_pad}};
        for (const auto& [name, p] : names) {
            auto* const tile = active_tiles::furn_at<active_tile_data>(to_abs(p));
            auto ticks = std::string{};
            if (const auto* const pad = dynamic_cast<countdown_tile*>(tile)) {
                ticks = " ticks " + std::to_string(pad->ticks) + " timer "
                      + std::to_string(to_turns<int>(pad->timer));
            }
            WARN(stage << " " << name << " at " << (p - at).x() << "," << (p - at).y() << " furn "
                       << here.furn(p).id().str() << " last "
                       << (tile ? to_turn<int>(tile->get_last_updated()) : -1) << ticks);
        }
    };
    report("before");
    capture("tiles_before");

    // The solar panel makes power for the one 10 minute tick that ends now, from the sunlight
    // that BN sums over that tick.
    const auto tick = sum_conditions(calendar::turn - 10_minutes, calendar::turn, to_abs(solar));
    WARN("sunlight sum " << tick.sunlight << " over 600 turns, daylight level "
                         << default_daylight_level() << " solar kJ "
                         << static_cast<int>(80 * tick.sunlight / default_daylight_level()) / 1000);
    get_distribution_grid_tracker().update(calendar::turn);
    report("after");
    // 100 kJ, less 12 lamp ticks of 3 kJ, plus one solar tick of 41 kJ.
    CHECK(cell->stored == 105);
    CHECK(here.furn(lamp) == furn_id("f_floor_lamp_on"));
    CHECK(here.furn(late_pad) == furn_id("f_null"));
    capture("tiles_after");
}

} // namespace
#endif
