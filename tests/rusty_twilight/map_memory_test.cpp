#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "map/map.h"
#    include "map_memory.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "overmap/overmapbuffer.h"
#    include "trap.h"
#    include "type_id.h"

#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Save known traps, overview map notes, seen overview squares and the map memory, so that CRT
/// can import them. One known trap exists and one is gone. The case calls the functions that the
/// drawing code calls, so only the named squares are remembered.
TEST_CASE_METHOD(native_saves, "rusty_twilight_map_memory", "[.][crt_native_map_memory]") {
    prepare("CRT Memory");
    set_time(calendar::turn_zero + 12_hours + 100_turns);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    auto& here = get_map();
    const auto origin = who.bub_pos();
    const auto abs = who.abs_pos();
    const auto omt = who.abs_omt_pos();
    WARN("survivor abs ms " << abs.x() << "," << abs.y() << "," << abs.z() << " omt " << omt.x()
                            << "," << omt.y() << "," << omt.z());
    capture("before");

    const auto trap_at = origin + point(2, 0);
    const auto gone_at = origin + point(-2, 0);
    here.trap_set(trap_at, tr_beartrap);
    who.add_known_trap(trap_at, tr_beartrap.obj());
    who.add_known_trap(gone_at, tr_beartrap.obj());
    CHECK(who.knows_trap(trap_at));
    CHECK(who.knows_trap(gone_at));
    CHECK(here.tr_at(gone_at).is_null());
    capture("traps");

    ACTIVE_OVERMAP_BUFFER.add_note(omt + point(3, 0), "CRT base 창고");
    ACTIVE_OVERMAP_BUFFER.add_note(omt + point(0, -5), "Hulk here");
    ACTIVE_OVERMAP_BUFFER.mark_note_dangerous(omt + point(0, -5), 2, true);
    ACTIVE_OVERMAP_BUFFER.set_seen(omt + point(3, 0));
    ACTIVE_OVERMAP_BUFFER.set_seen(omt + point(0, -5));
    capture("notes");

    who.prepare_map_memory_region(abs + point(-30, -30), abs + point(30, 30));
    const auto remember = [&](const point& d, const std::string& ter, const int symbol) {
        who.memorize_terrain_tile(abs + d, ter, 0, 0);
        who.memorize_symbol(abs + d, symbol);
    };
    // The room, and three squares of a second place far outside it.
    for (auto x = -4; x <= 4; ++x) { remember(point(x, -4), "t_wall", '#'); }
    for (auto x = -3; x <= 3; ++x) { remember(point(x, -3), "t_floor", '.'); }
    remember(point(20, 0), "t_floor", '.');
    remember(point(21, 0), "t_wall", '#');
    remember(point(22, 0), "t_grass", '.');
    who.memorize_tile(abs + point(20, 0), "f_chair", 0, 0);
    who.memorize_symbol(abs + point(20, 0), '#');
    who.memorize_tile(abs + point(2, 0), "tr_beartrap", 0, 0);
    who.memorize_symbol(abs + point(2, 0), '^');
    CHECK(who.get_memorized_symbol(abs + point(22, 0)) == '.');
    CHECK(who.get_terrain_tile(abs + point(22, 0)).tile == "t_grass");
    capture("remembered");
}

} // namespace
#endif
