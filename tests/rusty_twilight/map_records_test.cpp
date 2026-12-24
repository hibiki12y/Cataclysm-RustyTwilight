#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "overmap/overmap.h"
#    include "overmap/overmapbuffer.h"
#    include "scent_map.h"
#    include "type_id.h"
#    include "vehicle/vehicle.h"

#    include <string>
#    include <utility>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Save graffiti, a scent on the ground, a radio tower, a tracked vehicle and an
/// overmap scent trace, then let the ground scent spread for some turns.
TEST_CASE_METHOD(native_saves, "rusty_twilight_map_records", "[.][crt_native_map_records]") {
    prepare("CRT Scribe", point(8, 8));
    set_time(calendar::turn_zero + 2_days + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto roll = rng_scope{2654435761U};
    const auto origin = who.bub_pos();
    const auto omt = project_to<coords::omt>(who.abs_pos());
    who.scent = 0;
    g->scent.reset();

    here.set_graffiti(origin + point(1, 0), "THE DEAD WALK");
    here.set_graffiti(origin + point(-2, 1), "낙서 \"quoted\"\nsecond line");
    for (const auto offset : {point(1, 0), point(-2, 1)}) {
        const auto p = origin + offset;
        WARN("graffiti at " << offset.x << "," << offset.y << " abs " << (who.abs_pos() + offset)
                            << " '" << here.graffiti_at(p) << "'");
    }

    const auto spot = origin + point(2, 2);
    g->scent.set(spot, 500);
    g->scent.set(origin + point(-3, -3), 40);
    WARN("scent set at abs " << (who.abs_pos() + point(2, 2)) << " = 500, omt " << omt);

    auto towers = ACTIVE_OVERMAP_BUFFER.get_om_global(omt);
    WARN("radio towers before " << towers.om->radios.size());
    towers.om->radios.clear();
    const auto local_sm = project_to<coords::sm>(towers.local).xy();
    towers.om->radios
        .emplace_back(local_sm, 150, "Survivors at the school", radio_type::MESSAGE_BROADCAST);
    towers.om->radios.back().frequency = 7;
    towers.om->radios
        .emplace_back(local_sm + point(3, 4), 90, "Weather station", radio_type::WEATHER_RADIO);
    towers.om->radios.back().frequency = 42;

    auto* const bike =
        here.add_vehicle(vproto_id("bicycle"), origin + point(8, 0), 90_degrees, 0, 0);
    REQUIRE(bike != nullptr);
    bike->name = "Tracked bicycle";
    bike->tracking_on = true;
    ACTIVE_OVERMAP_BUFFER.add_vehicle(bike);
    WARN("tracked vehicle om_id " << bike->om_id << " omt "
                                  << project_to<coords::omt>(bike->abs_ms_location()));

    ACTIVE_OVERMAP_BUFFER.set_scent(omt, 300);
    ACTIVE_OVERMAP_BUFFER.set_scent(omt + point(1, 0), 80);
    WARN(
        "scent trace strength " << ACTIVE_OVERMAP_BUFFER.scent_at(omt).initial_strength << " at turn "
                                << to_turn<int>(ACTIVE_OVERMAP_BUFFER.scent_at(omt).creation_time));
    here.build_map_cache(0);
    capture("records");

    const auto at_spot = [&](const std::string& what) {
        WARN(what << ": raw scent spot " << g->scent.get_unsafe(spot) << " east "
                  << g->scent.get_unsafe(spot + point(1, 0)) << " two east "
                  << g->scent.get_unsafe(spot + point(2, 0)) << " far "
                  << g->scent.get_unsafe(origin + point(-3, -3)));
    };
    at_spot("turn 0");
    CHECK(g->scent.get_unsafe(spot) == 500);
    for (auto turn = 1; turn <= 100; ++turn) {
        calendar::turn += 1_turns;
        g->scent.update(origin, here);
        if (turn <= 5 || turn % 10 == 0) { at_spot("turn " + std::to_string(turn)); }
        if (turn == 1) { CHECK(g->scent.get_unsafe(spot) == 100); }
        if (turn == 10) {
            CHECK(g->scent.get_unsafe(spot) == 18);
            capture("records_10");
        }
        if (turn == 30) { CHECK(g->scent.get_unsafe(spot) == 0); }
    }
    capture("records_100");
    // Rain takes one point from every tile on each call.
    g->scent.set(spot, 3);
    for (auto n = 1; n <= 4; ++n) {
        g->scent.decay();
        at_spot("rain decay " + std::to_string(n));
        CHECK(g->scent.get_unsafe(spot) == std::max(0, 3 - n));
    }
    calendar::turn += 2_days;
    WARN("scent trace after 2 days "
         << ACTIVE_OVERMAP_BUFFER.scent_at(omt).initial_strength << " created "
         << to_turn<int>(ACTIVE_OVERMAP_BUFFER.scent_at(omt).creation_time));
    CHECK(ACTIVE_OVERMAP_BUFFER.scent_at(omt).initial_strength == 300);
    capture("records_later");
}

} // namespace
#endif
