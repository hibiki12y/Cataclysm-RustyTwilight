#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "active_tile_data_def.h"
#    include "avatar.h"
#    include "craft/multicooker_job.h"
#    include "data_vars.h"
#    include "distribution_grid.h"
#    include "game.h"
#    include "iexamine.h"
#    include "item.h"
#    include "item_factory.h"
#    include "itype.h"
#    include "iuse.h"
#    include "iuse_actor.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "overmap/overmap.h"
#    include "overmap/overmapbuffer.h"
#    include "recipe.h"
#    include "type_id.h"

#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto show_tile(const std::string& when, const tripoint_bub_ms& p) -> void {
    auto& here = get_map();
    auto text = std::string{};
    for (const auto* it : here.i_at(p)) {
        text += it->typeId().str() + " x" + std::to_string(it->charges) + " age_s "
              + std::to_string(to_seconds<int>(it->age())) + "; ";
    }
    WARN(when << " " << here.furn(p).id().str() << " holds " << text);
}

/// Save a burning kiln and arc furnace, a working multicooker and items that
/// wait for delayed_transform, then let the time pass and finish them. This
/// measures the start and end of each wait and what comes out.
TEST_CASE_METHOD(native_saves, "rusty_twilight_delayed_items", "[.][crt_native_delayed_items]") {
    prepare("CRT Waiting");
    set_time(calendar::turn_zero + 100_days + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    auto& here = get_map();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));

    const auto kiln = who.bub_pos() + point(-2, -2);
    const auto arc = who.bub_pos() + point(2, -2);
    const auto cooker = who.bub_pos() + point(2, 0);
    const auto battery_pos = who.bub_pos() + point(3, 0);

    // The player lights both furnaces through a yes/no question, which a test
    // cannot answer. Build the state that the lit furnace has, with the yield
    // of the source: (100 - (60 - 2 * fabrication)) percent of the volume.
    const auto lit =
        [&](const tripoint_bub_ms& p, const std::string& furn, const std::string& id,
            units::volume input) {
            here.furn_set(p, furn_id(furn));
            const auto output = (100 - (60 - 2 * 3)) * input / 100;
            const auto charges = itype_id(id)->charges_per_volume(output);
            auto product = item::spawn(id, calendar::turn);
            product->charges = charges;
            WARN(furn << " input_ml " << to_milliliter(input) << " fabrication 3 gives " << charges
                      << " " << id);
            here.add_item(p, std::move(product));
        };
    lit(kiln, "f_kiln_full", "unfinished_charcoal", 20_liter);
    lit(arc, "f_arcfurnace_full", "unfinished_cac2", 2_liter);

    auto om = ACTIVE_OVERMAP_BUFFER.get_om_global(project_to<coords::omt>(here.get_abs_sub()));
    om.om->set_electric_grid_connections(om.local, {});
    here.furn_set(cooker, furn_str_id("f_multicooker"));
    here.furn_set(battery_pos, furn_str_id("f_battery"));
    auto* const battery = active_tiles::furn_at<battery_tile>(map_local_to_abs(here, battery_pos));
    REQUIRE(battery);
    battery->mod_resource(1000);
    auto* const vars = here.furn_vars(cooker);
    REQUIRE(vars);
    vars->merge(here.furn(cooker)->default_vars, true);
    auto& grid = get_distribution_grid_tracker().grid_at(map_local_to_abs(here, cooker));
    const auto rec = recipe_id("meat_cooked");
    const auto before_charge = grid.get_resource();
    REQUIRE(multicooker::start_job(*vars, grid, *rec, 2));
    const auto report_vars = [&](const std::string& when) {
        for (const auto* key :
             {"ACTIVE", "RECIPE", "RESULT", "STARTTIME", "COOKTIME", "BATCHCOUNT", "PAID_PER_MIN",
              "CHARGE_START", "CHARGE_PER_MIN"}) {
            WARN(when << " cooker " << key << " = " << vars->get(key, std::string("(absent)")));
        }
        WARN(when << " grid charge " << grid.get_resource() << " turn "
                  << to_turn<int>(calendar::turn));
    };
    WARN("cooker grid before " << before_charge);
    report_vars("start");

    struct delayed {
        std::string id;
        std::string target;
        int age = 0;
    };
    auto all = std::vector<delayed>{};
    for (const auto* type : item_controller->all()) {
        const auto* const use = type->get_use("delayed_transform");
        if (use == nullptr) { continue; }
        const auto* const actor = dynamic_cast<const delayed_transform_iuse*>(use->get_actor_ptr());
        REQUIRE(actor != nullptr);
        all.push_back(
            {.id = type->get_id().str(),
             .target = actor->target.str(),
             .age = actor->transform_age});
    }
    WARN("delayed_transform items " << all.size());
    CHECK(all.size() == 25);
    // Each item one turn too young, then old enough.
    for (const auto& row : all) {
        const auto* const use = itype_id(row.id)->get_use("delayed_transform");
        auto young = item::spawn(row.id, calendar::turn - 1_turns * (row.age - 1));
        auto& a = who.i_add(std::move(young), false);
        use->call(who, a, false, who.bub_pos());
        CHECK(a.typeId().str() == row.id);
        a.detach();
        auto ripe = item::spawn(row.id, calendar::turn - 1_turns * row.age);
        auto& b = who.i_add(std::move(ripe), false);
        const auto charges = b.charges;
        use->call(who, b, false, who.bub_pos());
        auto inside = std::string{};
        if (!b.contents.empty()) {
            inside = b.contents.front().typeId().str() + " x"
                   + std::to_string(b.contents.front().charges);
        }
        WARN(row.id << " age_turns " << row.age << " -> " << b.typeId().str() << " charges "
                    << charges << " -> " << b.charges << " contains '" << inside << "' active "
                    << b.is_active() << " age_after_s " << to_seconds<int>(b.age()));
        CHECK(b.typeId().str() != row.id);
        b.detach();
    }

    // Items that wait in the save: half way and one hour before the end.
    for (const auto* id : {"tanning_hide", "drying_meat", "flask_yeast", "kiln_lit"}) {
        const auto* const use = itype_id(id)->get_use("delayed_transform");
        const auto* const actor = dynamic_cast<const delayed_transform_iuse*>(use->get_actor_ptr());
        auto waiting = item::spawn(id, calendar::turn - 1_turns * (actor->transform_age / 2));
        auto& kept = who.i_add(std::move(waiting), false);
        WARN(id << " waits " << actor->time_to_do(kept) << " turns");
    }

    show_tile("start kiln", kiln);
    show_tile("start arc", arc);
    capture("burning");

    const auto start = calendar::turn;
    calendar::turn = start + 2_hours - 1_turns;
    iexamine::arcfurnace_full(who, arc);
    show_tile("arc one turn early", arc);
    CHECK(here.furn(arc) == furn_id("f_arcfurnace_full"));
    calendar::turn = start + 2_hours;
    iexamine::arcfurnace_full(who, arc);
    show_tile("arc at 2 h", arc);
    CHECK(here.furn(arc) == furn_id("f_arcfurnace_empty"));
    calendar::turn = start + 6_hours - 1_turns;
    iexamine::kiln_full(who, kiln);
    show_tile("kiln one turn early", kiln);
    CHECK(here.furn(kiln) == furn_id("f_kiln_full"));
    calendar::turn = start + 6_hours;
    iexamine::kiln_full(who, kiln);
    show_tile("kiln at 6 h", kiln);
    CHECK(here.furn(kiln) == furn_id("f_kiln_empty"));
    report_vars("after 6 h");
    multicooker::end_job(*vars, grid);
    report_vars("after end_job");
    capture("finished");

    // Stopping half way refunds the grid for the minutes that are left.
    REQUIRE(multicooker::start_job(*vars, grid, *rec, 2));
    const auto paid = grid.get_resource();
    const auto cook = vars->get("COOKTIME", 0);
    calendar::turn += 1_turns * (cook / 2);
    multicooker::end_job(*vars, grid);
    WARN("stop half way: cooktime " << cook << " grid " << paid << " -> " << grid.get_resource());
}

} // namespace
#endif
