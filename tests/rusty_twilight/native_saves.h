#pragma once

#include "../catch/catch.hpp"
#include "../map_helpers.h"
#include "../state_helpers.h"
#include "avatar.h"
#include "calendar.h"
#include "cata_utility.h"
#include "coordinates.h"
#include "game.h"
#include "item.h"
#include "map/map.h"
#include "map/submap_load_manager.h"
#include "type_id.h"
#include "utils/path_info.h"
#include "world.h"

#include <cstdlib>
#include <filesystem>
#include <string>

namespace crt_test {

/// BN writes map files only with the real map generator. Workers load the map border in the
/// background and look at disable_mapgen when a job starts, so a job that a busy computer delays
/// past this switch would replace the test field with a real region, such as a lake with a boat.
/// Finish those jobs first.
inline auto use_real_mapgen() -> void {
    submap_loader.drain_lazy_loads();
    disable_mapgen = false;
}

/// The comparison script runs each hidden test with a fresh --user-dir.
/// Copy committed SQLite files and their WAL together while the game is idle.
struct native_saves {
    restore_on_out_of_scope<bool> mapgen{disable_mapgen};
    restore_on_out_of_scope<time_point> restore_turn{calendar::turn};

    auto prepare(const std::string& name, const point& offset = point(0, 0)) const -> void {
        clear_all_state();
        g->place_player_overmap(tripoint_abs_omt(100, 100, 0));
        // clear_all_state cleaned the old map. Arrival can load unrelated
        // vehicles and creatures on the new one, even outside the room.
        clear_map();
        auto& who = get_avatar();
        if (offset != point(0, 0)) { who.setpos(who.bub_pos() + offset); }
        who.name = name;
        who.setID(g->assign_npc_id(), true);
        auto& here = get_map();
        REQUIRE(here.get_vehicles().empty());
        for (auto y = -4; y <= 4; ++y) {
            for (auto x = -4; x <= 4; ++x) {
                const auto p = who.bub_pos() + point(x, y);
                const auto wall = std::abs(x) == 4 || std::abs(y) == 4;
                here.ter_set(p, ter_id(wall ? "t_wall" : "t_floor"));
                here.furn_set(p, furn_id("f_null"));
                here.i_clear(p);
            }
        }
        REQUIRE_FALSE(who.wear_item(item::spawn("jacket_leather"), false));
    }

    auto capture(const std::string& stage) const -> void {
        namespace fs = std::filesystem;
        REQUIRE(g->save(false));
        const auto out = fs::path(PATH_INFO::user_dir()) / stage;
        REQUIRE(fs::create_directory(out));
        fs::copy(g->get_active_world()->info->folder_path(), out, fs::copy_options::recursive);
        REQUIRE(fs::is_regular_file(out / "map.sqlite3"));
    }

    ~native_saves() { clear_all_state(); }
};

} // namespace crt_test
