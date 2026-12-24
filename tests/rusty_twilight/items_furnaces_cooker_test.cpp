#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "active_tile_data_def.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "craft/multicooker_job.h"
#    include "data_vars.h"
#    include "debug.h"
#    include "distribution_grid.h"
#    include "game.h"
#    include "iexamine.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "overmap/overmap.h"
#    include "overmap/overmapbuffer.h"
#    include "recipe.h"
#    include "type_id.h"

#    include <iostream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Both furniture multicookers on one grid: the price and time of batches, a running job in
/// each, the save, the refund of a stop, and the state one turn before, at and long after the end.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_items_furnaces_cooker", "[.][crt_native_items_furnaces_cooker]") {
    prepare("CRT Cook", point(8, 8));
    set_time(calendar::turn_zero + 100_days + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    auto& here = get_map();
    const auto plain = who.bub_pos() + point(2, -1);
    const auto improved = who.bub_pos() + point(2, 1);
    const auto battery_pos = who.bub_pos() + point(3, 0);

    auto om = ACTIVE_OVERMAP_BUFFER.get_om_global(project_to<coords::omt>(here.get_abs_sub()));
    om.om->set_electric_grid_connections(om.local, {});
    here.furn_set(plain, furn_str_id("f_multicooker"));
    here.furn_set(improved, furn_str_id("f_multicooker_improved"));
    here.furn_set(battery_pos, furn_str_id("f_battery"));
    auto* const battery = active_tiles::furn_at<battery_tile>(map_local_to_abs(here, battery_pos));
    REQUIRE(battery);
    auto& grid = get_distribution_grid_tracker().grid_at(map_local_to_abs(here, plain));
    REQUIRE(&grid == &get_distribution_grid_tracker().grid_at(map_local_to_abs(here, improved)));

    // Too little energy to start: the examine function returns before its menu.
    battery->mod_resource(4);
    // BN makes its menu object before it looks at the battery, and logs that in a test.
    capture_debugmsg_during([&] {
        iexamine::multicooker(who, plain);
        iexamine::multicooker(who, improved);
    });
    std::cout << "MEASURE cooker examine with 4 charges: active "
              << here.furn_vars(plain)->get("ACTIVE", false) << " grid " << grid.get_resource()
              << std::endl;
    battery->mod_resource(996);

    const auto vars_of = [&](const tripoint_bub_ms& p) -> data_vars::data_set& {
        auto* const vars = here.furn_vars(p);
        vars->merge(here.furn(p)->default_vars, true);
        return *vars;
    };
    const auto report = [&](const std::string& when, const tripoint_bub_ms& p) {
        const auto& vars = vars_of(p);
        std::cout << "MEASURE cooker " << when << " " << here.furn(p).id().str() << " turn "
                  << to_turn<int>(calendar::turn) << " grid " << grid.get_resource();
        for (const auto* key :
             {"ACTIVE", "RECIPE", "RESULT", "STARTTIME", "COOKTIME", "BATCHCOUNT", "PAID_PER_MIN",
              "CHARGE_START", "CHARGE_PER_MIN", "CRAFTSPEEDMULT", "CATEGORYIDS", "RECIPEIDS"}) {
            std::cout << " | " << key << "=" << vars.get(key, std::string("(absent)"));
        }
        std::cout << std::endl;
    };
    report("default", plain);
    report("default", improved);
    for (const auto* id : {"meat_cooked", "water_clean", "water_clean_using_water_purifier"}) {
        const auto& rec = recipe_id(id).obj();
        std::cout << "MEASURE cooker recipe " << id << " result " << rec.result().str() << " makes "
                  << rec.makes_amount() << " subcategory " << rec.subcategory << std::endl;
        for (const auto& p : {plain, improved}) {
            for (const auto batch : {1, 2, 5, 6, 20, 50}) {
                const auto cost = multicooker::calculate_job_cost(vars_of(p), rec, batch);
                std::cout << "MEASURE cooker cost " << here.furn(p).id().str() << " " << id
                          << " batch " << batch << " turns " << to_turns<int>(cost.duration)
                          << " charges " << cost.charges << std::endl;
            }
        }
    }

    const auto start = calendar::turn;
    REQUIRE(multicooker::start_job(vars_of(plain), grid, recipe_id("meat_cooked").obj(), 3));
    report("started", plain);
    REQUIRE(multicooker::start_job(vars_of(improved), grid, recipe_id("water_clean").obj(), 2));
    report("started", improved);
    capture("running");

    // A stop after 100 seconds pays back the minutes that are left.
    calendar::turn = start + 100_turns;
    const auto before = grid.get_resource();
    auto stopped = vars_of(plain);
    multicooker::end_job(stopped, grid);
    std::cout << "MEASURE cooker stop plain after 100 s grid " << before << " -> "
              << grid.get_resource() << std::endl;
    grid.mod_resource(before - grid.get_resource());

    calendar::turn = start + 10_minutes;
    report("after 10 min", plain);
    report("after 10 min", improved);
    capture("ten_minutes");

    // Take the product as the examine menu does (the menu cannot run in a test).
    calendar::turn = start + 3_days;
    report("after 3 days", plain);
    for (const auto& p : {plain, improved}) {
        auto& vars = vars_of(p);
        const auto dish =
            item::spawn(vars.get("RESULT"), calendar::turn, vars.get("BATCHCOUNT", 1));
        std::cout << "MEASURE cooker take " << here.furn(p).id().str() << " product "
                  << dish->typeId().str() << " charges " << dish->charges << " liquid "
                  << dish->made_of(LIQUID) << " age_s " << to_seconds<int>(dish->age()) << std::endl;
        multicooker::end_job(vars, grid);
        report("taken", p);
    }
    capture("taken");
}

} // namespace
#endif
