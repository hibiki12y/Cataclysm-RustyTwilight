#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "data_vars.h"
#    include "fluid_grid.h"
#    include "game.h"
#    include "map/map.h"
#    include "native_saves.h"
#    include "overmap/overmap.h"
#    include "overmap/overmapbuffer.h"
#    include "type_id.h"

#    include <iostream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// A grid of two map tiles with plumbed tanks and a sink, water and gasoline in it. Save it,
/// then water of both kinds, then a stored amount above the capacity and one tank less, to
/// measure what BN keeps.
TEST_CASE_METHOD(native_saves, "rusty_twilight_fluid_grid", "[.][crt_native_b_fluid_storage]") {
    prepare("CRT Plumber", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    const auto at = get_avatar().bub_pos();
    fluid_grid::load(here);

    // All devices go into one overmap tile, outside the room.
    const auto abs_at = map_local_to_abs(here, at);
    const auto omt = project_to<coords::omt>(abs_at);
    const auto corner = abs_to_map_local(here, project_to<coords::ms>(omt));
    const auto local = abs_at - project_to<coords::ms>(omt);
    const auto row = local.y() < 12 ? 20 : 2;
    const auto place = [&](const int n, const std::string& id) {
        const auto p = corner + point(2 + 2 * n, row);
        REQUIRE(std::abs((p - at).y()) > 4);
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id(id));
        fluid_grid::on_structure_changed(map_local_to_abs(here, p));
        return p;
    };
    const auto fuel = place(0, "f_standing_tank_plumbed");
    const auto water_tank = place(1, "f_standing_tank_plumbed");
    const auto spare = place(2, "f_standing_tank_plumbed");
    const auto sink = place(3, "f_sink");
    const auto east = project_remain<coords::om>(omt).remainder_tripoint.x() < OMAPX - 1;
    const auto node = omt + tripoint_rel_omt{east ? 1 : -1, 0, 0};
    REQUIRE(fluid_grid::add_grid_connection(omt, node));
    const auto abs_of = [&](const tripoint_bub_ms& p) { return map_local_to_abs(here, p); };
    const auto om = ACTIVE_OVERMAP_BUFFER.get_om_global(omt);
    std::cout << "MEASURE fluid overmap " << om.om->pos().x() << "," << om.om->pos().y() << " tile "
              << om.local.x() << "," << om.local.y() << "," << om.local.z() << " node offset_x "
              << (node - omt).x() << std::endl;

    const auto show = [&](const std::string& stage) {
        const auto stats = fluid_grid::storage_stats_at(node);
        std::cout << "MEASURE fluid " << stage << " stored_ml " << units::to_milliliter(stats.stored)
                  << " capacity_ml " << units::to_milliliter(stats.capacity);
        for (const auto& [type, volume] : stats.stored_by_type) {
            std::cout << " | " << type.str() << " " << units::to_milliliter(volume) << " ml "
                      << fluid_grid::liquid_charges_at(node, type) << " charges";
        }
        std::cout << std::endl;
        for (const auto& [pos, state] : fluid_grid::storage_for(*om.om)) {
            std::cout << "MEASURE fluid " << stage << " overmap record pos " << pos.x() << ","
                      << pos.y() << "," << pos.z() << " capacity_ml "
                      << units::to_milliliter(state.capacity);
            for (const auto& [type, volume] : state.stored_by_type) {
                std::cout << " " << type.str() << "=" << units::to_milliliter(volume);
            }
            std::cout << std::endl;
        }
        for (const auto& p : {fuel, water_tank, spare, sink}) {
            std::cout << "MEASURE fluid " << stage << " furniture " << here.furn(p).id().str()
                      << " assigned '"
                      << here.furn_vars(p)->get("fluid_grid_assigned_liquid", std::string()) << "'"
                      << std::endl;
        }
    };

    show("empty");
    REQUIRE(fluid_grid::assign_tank_liquid(abs_of(fuel), itype_id("gasoline")));
    REQUIRE(fluid_grid::assign_tank_liquid(abs_of(water_tank), itype_id("water")));
    const auto gas = fluid_grid::add_liquid_charges(node, itype_id("gasoline"), 500);
    const auto water = fluid_grid::add_liquid_charges(node, itype_id("water"), 40);
    std::cout << "MEASURE fluid added gasoline " << gas << " water " << water << std::endl;
    show("filled");
    capture("filled");

    const auto clean = fluid_grid::add_liquid_charges(node, itype_id("water_clean"), 8);
    std::cout << "MEASURE fluid added water_clean " << clean << std::endl;
    show("clean water added to dirty");
    const auto used = fluid_grid::drain_liquid_charges(node, itype_id("water"), 12);
    std::cout << "MEASURE fluid drained water " << used << std::endl;
    show("drained");
    capture("drained");

    const auto much = fluid_grid::add_liquid_charges(node, itype_id("gasoline"), 100000);
    std::cout << "MEASURE fluid added gasoline to the limit " << much << std::endl;
    show("full");
    capture("full");

    // A record above the capacity, as a wrong save would have it. BN reads it when it builds
    // the grid again.
    auto& records = fluid_grid::storage_for(*om.om);
    REQUIRE_FALSE(records.empty());
    records.begin()->second.stored_by_type[itype_id("diesel")] = 900_liter;
    records.begin()->second.stored_by_type[itype_id("water")] += 3_liter;
    show("record above capacity, grid not rebuilt");
    capture("over_capacity_record");
    fluid_grid::load(here);
    show("record above capacity, grid rebuilt");
    capture("over_capacity_rebuilt");
}

} // namespace
#endif
