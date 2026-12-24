#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "game.h"
#    include "map/map.h"
#    include "map_memory.h"
#    include "native_saves.h"
#    include "output.h"
#    include "overmap/overmapbuffer.h"
#    include "overmap/overmapbuffer_registry.h"
#    include "trap.h"
#    include "type_id.h"
#    include "utils/path_info.h"
#    include "world.h"

#    include <filesystem>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

namespace fs = std::filesystem;

/// The files of the survivor in the saved world: the squares in `<player>.mm1`, the notes in
/// `<player>.seen.*`, or the same records in `<player>.sqlite3`.
auto has_player_records(const fs::path& stage) -> bool {
    for (const auto& entry : fs::directory_iterator(stage)) {
        const auto name = entry.path().filename().string();
        if (name.starts_with("#") &&
            (name.ends_with(".sqlite3") || name.find(".mm1") != std::string::npos ||
             name.find(".seen.") != std::string::npos)) {
            return true;
        }
    }
    return false;
}

/// What the survivor remembers, which BN writes to the player's own files. CRT reads the squares
/// of both signs of a region border, line-drawing codes, tile names without a symbol, the notes
/// of the overmap with a danger radius, and the traps that the survivor knows.
/// - map_memory: squares, notes and traps are set up, and the world is saved.
/// - map_memory_vanished: one known trap is disarmed, so that the record names a trap that is gone.
/// Nothing here is random.
TEST_CASE_METHOD(native_saves, "rusty_twilight_map_memory", "[.][crt_native_map_memory]") {
    prepare("CRT Memory");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto at = who.bub_pos();
    const auto to_abs = [&](const tripoint_bub_ms& p) { return map_local_to_abs(here, p); };

    // Far enough from the room not to be in sight, near enough to be inside CRT's 5 by 5 tiles.
    const auto east = at + point(20, 0);
    const auto north = at + point(0, -20);
    const auto tiles_only = at + point(-20, 0);
    const auto ground_only = at + point(-20, 1);
    const auto edge_west = at + point(-1, 20);
    const auto edge_east = at + point(1, 20);
    who.prepare_map_memory_region(to_abs(at + point(-30, -30)), to_abs(at + point(30, 30)));
    who.memorize_symbol(to_abs(east), '!');
    who.memorize_symbol(to_abs(north), LINE_XOXO);
    who.memorize_tile(to_abs(tiles_only), "f_chair", 0, 0);
    who.memorize_terrain_tile(to_abs(tiles_only), "t_floor", 0, 0);
    who.memorize_terrain_tile(to_abs(ground_only), "t_grass", 0, 0);
    who.memorize_symbol(to_abs(edge_west), '<');
    who.memorize_symbol(to_abs(edge_east), '>');
    CHECK(who.get_memorized_symbol(to_abs(east)) == '!');
    CHECK(who.get_memorized_symbol(to_abs(north)) == LINE_XOXO);
    CHECK(who.get_memorized_symbol(to_abs(tiles_only)) == 0);
    CHECK(who.get_memorized_tile(to_abs(tiles_only)).tile == "f_chair");

    const auto home = project_to<coords::omt>(to_abs(at));
    auto& overmap = get_overmapbuffer(who.get_dimension());
    overmap.add_note(home + point(2, 0), "cache");
    overmap.add_note(home + point(0, 2), "zombies");
    overmap.mark_note_dangerous(home + point(0, 2), 3, true);
    overmap.add_note(home + tripoint(1, 1, -1), "line one\nline two");

    // A trap that stays, and one that is removed after the survivor knew it.
    const auto kept = at + point(3, 3);
    const auto vanished = at + point(-3, 3);
    for (const auto& p : {kept, vanished}) {
        here.trap_set(p, tr_beartrap);
        who.add_known_trap(p, tr_beartrap.obj());
    }
    CHECK(who.knows_trap(kept));

    capture("map_memory");
    REQUIRE(has_player_records(fs::path(PATH_INFO::user_dir()) / "map_memory"));

    here.trap_set(vanished, tr_null);
    capture("map_memory_vanished");
    CHECK(who.knows_trap(kept));
    CHECK(here.tr_at(vanished).is_null());
}

} // namespace
#endif
