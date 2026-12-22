#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "creature.h"
#    include "effect.h"
#    include "game.h"
#    include "game/bodypart.h"
#    include "item.h"
#    include "map/field_type.h"
#    include "map/map.h"
#    include "math/line.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <algorithm>
#    include <array>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// The longest time left of an effect on any body part, or zero without it.
auto time_left(const Creature& who, const std::string& id) -> time_duration {
    auto longest = 0_turns;
    for (const auto* const e : who.get_all_effects_of_type(efftype_id(id))) {
        if (!e->is_removed()) { longest = std::max(longest, e->get_duration()); }
    }
    return longest;
}

/// Kill a boomer and a huge boomer next to the survivor and five zombies, first
/// with bare eyes and then with sealed goggles. A boomer blinds only the
/// survivor. A huge boomer blinds every neighbor and covers it in glowing goo,
/// which is a light and not radiation. Goggles stop the blindness only. Both
/// deaths take 250 moves from adjacent monsters. Each resistance roll against the
/// blindness has one possible result, and a "grabbed" effect during the blast
/// keeps the zombies from stumbling away. The seed is pinned because goo that
/// hits the goggles does not stick, and BN then draws another body part.
TEST_CASE_METHOD(native_saves, "rusty_twilight_bile_release", "[.][crt_native_bile_release]") {
    prepare("CRT Bile", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto center = origin + point_east;
    const auto eyes = bodypart_id("eyes");
    const auto grabbed = efftype_id("grabbed");
    REQUIRE_FALSE(who.wield(item::spawn("nodachi")));
    who.set_skill_level(skill_id("melee"), 10);
    who.set_skill_level(skill_id("cutting"), 10);
    // Three zombies touch the boomer. The other two are one step too far away.
    const auto offsets =
        std::array{point(1, 0), point(0, -1), point(1, 1), point(2, 0), point(0, 2)};
    struct sample {
        std::string stage;
        std::string source;
        bool goggles = false;
        bool glows = false;
        int peak = 0;
        time_duration blind = 0_turns;
    };
    // The goggles stay on, so the stages with bare eyes come first.
    const auto cases = std::array{
        sample{.stage = "boomer", .source = "mon_boomer", .peak = 1, .blind = 24_turns},
        sample{.stage = "huge",
               .source = "mon_boomer_huge",
               .glows = true,
               .peak = 2,
               .blind = 25_turns},
        sample{.stage = "boomer_goggles", .source = "mon_boomer", .goggles = true, .peak = 1},
        sample{.stage = "huge_goggles",
               .source = "mon_boomer_huge",
               .goggles = true,
               .glows = true,
               .peak = 2}};
    const auto place = [&](const std::string& id, const tripoint_bub_ms& p) -> monster& {
        auto* const m = g->place_critter_at(mtype_id(id), p);
        REQUIRE(m != nullptr);
        m->no_extra_death_drops = true;
        m->set_moves(0);
        m->add_effect(efftype_id("stunned"), 60_turns);
        return *m;
    };
    for (const auto& row : cases) {
        CAPTURE(row.stage);
        clear_fields(0);
        who.setpos(origin);
        // Erase the old effects too. BN overlooks a new effect behind a removed one.
        who.clear_effects();
        who.process_effects();
        who.set_pain(0);
        who.healall(1000);
        who.set_stamina(who.get_stamina_max());
        for (const auto& p : here.points_in_radius(center, 15)) {
            if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
            here.i_clear(p);
            here.ter_set(p, ter_id("t_dirt"));
            here.furn_set(p, furn_id("f_null"));
            here.set_radiation(p, 0);
        }
        if (row.goggles && who.get_env_resist(eyes) == 0) {
            REQUIRE_FALSE(who.wear_item(item::spawn("survivor_goggles"), false));
        }
        // 15 dice never lose to the 2 dice of a boomer or the 5 dice of a huge one.
        REQUIRE(who.get_env_resist(eyes) == (row.goggles ? 15 : 0));
        const auto roll = rng_scope{2654435761U};
        auto& source = place(row.source, center);
        source.set_hp(1);
        for (const auto& offset : offsets) {
            REQUIRE(place("mon_zombie", center + offset).get_hp() == 80);
        }
        REQUIRE(time_left(who, "boomered") == 0_turns);
        REQUIRE(time_left(who, "glowing") == 0_turns);
        const auto dose = who.get_rad();
        const auto health = who.get_hp();
        here.build_map_cache(0);
        capture(row.stage + "_alive");
        for (const auto& offset : offsets) {
            g->critter_at<monster>(center + offset)->add_effect(grabbed, 60_turns);
        }
        {
            const auto death_roll = rng_scope{2654435761U};
            source.set_hp(-7);
            source.die(&who);
            g->cleanup_dead();
        }
        REQUIRE(g->critter_at<monster>(center) == nullptr);
        CHECK(here.i_at(center).empty());

        CHECK(time_left(who, "boomered") == row.blind);
        CHECK(time_left(who, "glowing") == (row.glows ? 4_minutes : 0_turns));
        CHECK(who.get_rad() == dose);
        CHECK(who.get_hp() == health);
        for (const auto& offset : offsets) {
            CAPTURE(offset);
            auto* const m = g->critter_at<monster>(center + offset);
            REQUIRE(m != nullptr);
            REQUIRE(m->remove_effect(grabbed));
            const auto adjacent = square_dist(point_zero, offset) == 1;
            const auto soaked = adjacent && row.glows;
            CHECK(m->get_hp() == 80);
            CHECK(m->get_moves() == (adjacent ? -250 : 0));
            CHECK(time_left(*m, "boomered") == (soaked ? 25_turns : 0_turns));
            CHECK(time_left(*m, "glowing") == (soaked ? 4_minutes : 0_turns));
        }
        // The bile fills the first ring. The draws only place the rest in the second ring.
        auto outer = 0;
        for (const auto& p : here.points_in_radius(center, 15)) {
            const auto bile = here.get_field_intensity(p, fd_bile);
            const auto ring = square_dist(center, p);
            CAPTURE(p, ring);
            CHECK(here.get_radiation(p) == 0);
            if (ring <= 1) {
                CHECK(bile == row.peak);
            } else if (ring == 2) {
                CHECK(bile <= row.peak);
                outer += bile;
            } else {
                CHECK(bile == 0);
            }
        }
        // 15 or 30 units leave 6 or 12 for the second ring. BN can draw a full
        // square again there and lose that unit.
        CHECK(outer > 0);
        CHECK(outer <= (row.glows ? 12 : 6));
        capture(row.stage);
    }
}

} // namespace
#endif
