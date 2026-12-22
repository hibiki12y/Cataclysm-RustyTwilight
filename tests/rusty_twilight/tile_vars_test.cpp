#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "active_tile_data.h"
#    include "active_tile_data_def.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "craft/multicooker_job.h"
#    include "data_vars.h"
#    include "distribution_grid.h"
#    include "game.h"
#    include "hsv_color.h"
#    include "item.h"
#    include "json.h"
#    include "map/map.h"
#    include "map/mapbuffer.h"
#    include "map/submap.h"
#    include "map/utils/map_utils.h"
#    include "native_saves.h"
#    include "recipe.h"
#    include "type_id.h"
#    include "world.h"

#    include <cstdlib>
#    include <map>
#    include <set>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

using variables = std::map<std::string, std::string>;
using tile_variables = std::map<tripoint_abs_ms, variables>;

struct area_variables {
    tile_variables furniture;
    tile_variables terrain;
};

auto copy_of(const data_vars::data_set& vars) -> variables { return {vars.begin(), vars.end()}; }

/// The variables that the loaded map holds. BN also keeps empty sets, which it does not save.
auto read_live(const std::set<tripoint_abs_omt>& omts) -> area_variables {
    auto& buffer = get_map().get_mapbuffer();
    auto result = area_variables{};
    for (const auto& omt : omts) {
        for (const auto& offset : {point(0, 0), point(1, 0), point(0, 1), point(1, 1)}) {
            const auto at = project_to<coords::sm>(omt) + offset;
            const submap* const sm = buffer.lookup_submap_in_memory(at);
            REQUIRE(sm != nullptr);
            for (const auto& local : submap_tiles()) {
                const auto p = project_to<coords::ms>(at) + local.raw();
                const auto& furniture = sm->get_furn_vars(local);
                const auto& terrain = sm->get_ter_vars(local);
                if (!furniture.empty()) { result.furniture.emplace(p, copy_of(furniture)); }
                if (!terrain.empty()) { result.terrain.emplace(p, copy_of(terrain)); }
            }
        }
    }
    return result;
}

/// One saved list holds a position in the submap, then an object with its variables, and so on.
auto collect(JsonArray rows, const tripoint_abs_ms& corner, tile_variables& out) -> void {
    while (rows.has_more()) {
        const auto at = rows.next_array();
        REQUIRE(at.size() == 2);
        const auto p = corner + point(at.get_int(0), at.get_int(1));
        auto vars = variables{};
        const auto saved = rows.next_object();
        for (const auto& member : saved) { vars.emplace(member.name(), member.get_string()); }
        REQUIRE(out.emplace(p, vars).second);
    }
}

/// The variables that BN wrote to the map files of the world.
auto read_saved(const std::set<tripoint_abs_omt>& omts) -> area_variables {
    const auto dimension = get_map().get_mapbuffer().get_dimension_id().str();
    auto result = area_variables{};
    for (const auto& omt : omts) {
        CAPTURE(omt);
        REQUIRE(g->get_active_world()->read_map_omt(dimension, omt, [&](JsonIn& json) {
            json.start_array();
            while (!json.end_array()) {
                const auto row = json.get_object();
                row.allow_omitted_members();
                const auto at = row.get_array("coordinates");
                const auto corner = project_to<coords::ms>(
                    tripoint_abs_sm(at.get_int(0), at.get_int(1), at.get_int(2)));
                collect(row.get_array("furniture_vars"), corner, result.furniture);
                collect(row.get_array("terrain_vars"), corner, result.terrain);
            }
        }));
    }
    return result;
}

/// Furniture and terrain each keep named texts on a tile. This test checks which of them BN writes
/// to a save, and what happens to them when the tile changes. CRT imports both saves.
/// - tile_vars: a multicooker at work, a marked box, painted furniture and floor, texts with
///   special characters, and tiles in the corners of a submap and at the same place in two submaps.
/// - tile_vars_changed: the cooker is moved, the box is taken down, other furniture and terrain is
///   replaced or removed, and rubble covers one tile.
/// The map files are read back after each save and compared with the loaded map. Nothing here is
/// random.
TEST_CASE_METHOD(native_saves, "rusty_twilight_tile_vars", "[.][crt_native_tile_vars]") {
    prepare("CRT Labels");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    const auto at = get_avatar().bub_pos();
    const auto cooker = at + point(-2, -2);
    const auto moved_cooker = at + point(-2, -1);
    const auto battery = at + point(-1, -2);
    const auto box = at + point(1, -2);
    const auto dropped_box = at + point(1, -1);
    const auto chair = at + point(2, 0);
    const auto table = at + point(-2, 1);
    const auto painted_floor = at + point(0, 2);
    const auto wreck = at + point(2, 2);
    const auto untouched = at + point(-1, 2);
    // Two submaps outside the room, side by side.
    const auto west = tripoint_bub_ms(at.x() - at.x() % SEEX, at.y() - at.y() % SEEY + 2 * SEEY, 0);
    const auto east = west + point(SEEX, 0);
    const auto first_tile = west;
    const auto last_tile = west + point(SEEX - 1, SEEY - 1);
    const auto west_twin = west + point(3, 7);
    const auto east_twin = east + point(3, 7);

    const auto to_abs = [&](const tripoint_bub_ms& p) { return map_local_to_abs(here, p); };
    const auto home = project_to<coords::omt>(to_abs(at));
    auto omts = std::set<tripoint_abs_omt>{};
    for (const auto& p :
         {cooker, moved_cooker, battery, box, dropped_box, chair, table, painted_floor, wreck,
          untouched, first_tile, last_tile, east_twin}) {
        const auto omt = project_to<coords::omt>(to_abs(p));
        // CRT imports 5 by 5 overmap tiles around the survivor.
        REQUIRE(std::abs(omt.x() - home.x()) <= 2);
        REQUIRE(std::abs(omt.y() - home.y()) <= 2);
        omts.insert(omt);
    }

    const auto& paint = data_vars::TINT_COLOR_VAR_NAME;
    const auto& paint_fg = data_vars::TINT_COLOR_FG_VAR_NAME;
    const auto& paint_bg = data_vars::TINT_COLOR_BG_VAR_NAME;
    const auto red = RGBColor{200, 40, 40, 255};
    const auto glass = RGBColor{10, 20, 30, 128};
    const auto floor_text = variables{{"note", "floor"}, {paint, "#c82828ff"}};
    const auto odd_texts = variables{
        {"empty", ""},
        {"key with space", " padded "},
        {"quoted", "He wrote \"no\".\\\nThen he left."},
        {"unicode", "caf\u00e9 \ubb38"}};

    // The furniture brings its default variables. A job adds the others and takes grid energy.
    here.furn_set(cooker, furn_id("f_multicooker"));
    here.furn_set(battery, furn_id("f_battery"));
    auto* const cell = active_tiles::furn_at<battery_tile>(to_abs(battery));
    REQUIRE(cell != nullptr);
    cell->mod_resource(1000);
    CHECK(copy_of(*here.furn_vars(cooker)) == copy_of(furn_id("f_multicooker")->default_vars));
    REQUIRE(here.furn_vars(cooker)->get("CHARGE_PER_MIN") == "10");
    REQUIRE(multicooker::start_job(
        *here.furn_vars(cooker), get_distribution_grid_tracker().grid_at(to_abs(cooker)),
        *recipe_id("meat_cooked"), 1));
    here.furn_vars(cooker)->set("CHARGE_PER_MIN", "7");

    here.furn_set(box, furn_id("f_cardboard_box"));
    here.furn_vars(box)->set("label", "winter coats");
    here.furn_set(chair, furn_id("f_chair"));
    for (const auto& [key, value] : odd_texts) { here.furn_vars(chair)->set(key, value); }
    for (const auto& p : {table, wreck}) {
        here.furn_set(p, furn_id("f_table"));
        here.furn_vars(p)->set("note", "table");
        here.furn_vars(p)->set(paint_fg, red);
        here.furn_vars(p)->set(paint_bg, glass);
        here.ter_vars(p)->set("note", "floor");
        here.ter_vars(p)->set(paint, red);
    }
    here.ter_vars(painted_floor)->set(paint, red);

    // A map tile that is still uniform is not saved at all, so the ground must differ from grass.
    for (const auto& p : {first_tile, last_tile, west_twin, east_twin}) {
        REQUIRE(here.ter_set(p, ter_id("t_floor")));
    }
    here.ter_vars(first_tile)->set("corner", "first");
    here.ter_vars(last_tile)->set("corner", "last");
    // Variables of furniture can also stand on a tile without furniture.
    here.furn_vars(west_twin)->set("twin", "west");
    here.furn_vars(east_twin)->set("twin", "east");
    // A look at a tile creates empty sets, which BN does not save.
    CHECK(here.furn_vars(untouched)->empty());
    CHECK(here.ter_vars(untouched)->empty());

    capture("tile_vars");
    const auto before = read_saved(omts);
    const auto live_before = read_live(omts);
    CHECK(before.furniture == live_before.furniture);
    CHECK(before.terrain == live_before.terrain);
    REQUIRE(before.furniture.size() == 7);
    REQUIRE(before.terrain.size() == 5);
    const auto& job = before.furniture.at(to_abs(cooker));
    CHECK(job.size() == 10);
    CHECK(job.at("ACTIVE") == "true");
    CHECK(job.at("RECIPE") == "meat_cooked");
    CHECK(job.at("RESULT") == "meat_cooked");
    CHECK(job.at("STARTTIME") == std::to_string(to_turn<int>(calendar::turn)));
    CHECK(job.at("COOKTIME") == "900");
    CHECK(job.at("CHARGE_START") == "10");
    CHECK(job.at("CHARGE_PER_MIN") == "7");
    CHECK(before.furniture.at(to_abs(box)) == variables{{"label", "winter coats"}});
    CHECK(before.furniture.at(to_abs(chair)) == odd_texts);
    for (const auto& p : {table, wreck}) {
        CHECK(before.furniture.at(to_abs(p))
              == variables{{"note", "table"}, {paint_fg, "#c82828ff"}, {paint_bg, "#0a141e80"}});
        CHECK(before.terrain.at(to_abs(p)) == floor_text);
    }
    CHECK(before.terrain.at(to_abs(painted_floor)) == variables{{paint, "#c82828ff"}});
    CHECK(before.terrain.at(to_abs(first_tile)) == variables{{"corner", "first"}});
    CHECK(before.terrain.at(to_abs(last_tile)) == variables{{"corner", "last"}});
    CHECK(before.furniture.at(to_abs(west_twin)) == variables{{"twin", "west"}});
    CHECK(before.furniture.at(to_abs(east_twin)) == variables{{"twin", "east"}});

    REQUIRE(here.move_furn(cooker, moved_cooker));
    map_funcs::take_down_deployed_furniture(box, dropped_box);
    here.furn_set(chair, furn_id("f_table"));
    here.furn_set(table, furn_id("f_null"));
    REQUIRE(here.ter_set(painted_floor, ter_id("t_dirt")));
    here.make_rubble(wreck, furn_id("f_rubble"), ter_id("t_dirt"), true);
    here.ter_vars(first_tile)->clear();

    capture("tile_vars_changed");
    const auto after = read_saved(omts);
    const auto live_after = read_live(omts);
    CHECK(after.furniture == live_after.furniture);
    CHECK(after.terrain == live_after.terrain);
    REQUIRE(after.furniture.size() == 5);
    REQUIRE(after.terrain.size() == 4);
    // The job moves with the cooker, but the default variables get their first values again.
    auto moved_job = job;
    moved_job["CHARGE_PER_MIN"] = "10";
    CHECK(after.furniture.at(to_abs(moved_cooker)) == moved_job);
    // The item keeps the variables of the box.
    REQUIRE(here.i_at(dropped_box).size() == 1);
    const auto& packed = here.i_at(dropped_box).only_item();
    CHECK(packed.typeId() == itype_id("box_large"));
    CHECK(packed.get_var("label") == "winter coats");
    // New furniture and new terrain take over the old variables. Only no furniture removes them.
    CHECK(here.furn(chair) == furn_id("f_table"));
    CHECK(after.furniture.at(to_abs(chair)) == odd_texts);
    CHECK(after.terrain.at(to_abs(table)) == floor_text);
    CHECK(here.ter(painted_floor) == ter_id("t_dirt"));
    CHECK(after.terrain.at(to_abs(painted_floor)) == variables{{paint, "#c82828ff"}});
    // Rubble removes the paint and keeps the rest.
    CHECK(here.furn(wreck) == furn_id("f_rubble"));
    CHECK(after.furniture.at(to_abs(wreck)) == variables{{"note", "table"}});
    CHECK(after.terrain.at(to_abs(wreck)) == variables{{"note", "floor"}});
    CHECK(after.terrain.at(to_abs(last_tile)) == variables{{"corner", "last"}});
    CHECK(after.furniture.at(to_abs(west_twin)) == variables{{"twin", "west"}});
    CHECK(after.furniture.at(to_abs(east_twin)) == variables{{"twin", "east"}});
}

} // namespace
#endif
