#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "game.h"
#    include "json.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "mtype.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <sstream>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// BN keeps the birth date private, so read it from the saved form.
auto birth_date(const monster& m) -> int {
    auto out = std::ostringstream{};
    auto jsout = JsonOut(out);
    m.serialize(jsout);
    auto in = std::istringstream(out.str());
    auto jsin = JsonIn(in);
    const auto data = jsin.get_object();
    data.allow_omitted_members();
    return data.has_int("baby_timer") ? data.get_int("baby_timer") : -1;
}

/// Give an animal without a birth date one that falls on the given time: BN
/// sets it to now plus the species interval on the first call.
auto set_birth(monster& m, const time_duration& interval, const time_point& at) -> void {
    const auto now = calendar::turn;
    calendar::turn = at - interval;
    m.try_reproduce();
    calendar::turn = now;
    REQUIRE(birth_date(m) == to_turn<int>(at));
}

auto describe(const std::string& what, const monster& m) -> void {
    WARN(what << " " << m.type->id.str() << " faction " << m.faction.id().str() << " (type "
              << m.type->default_faction.id().str() << ") underwater " << m.is_underwater()
              << " fish_population " << m.fish_population << " baby_timer " << birth_date(m)
              << " turn " << to_turn<int>(calendar::turn));
}

/// Save monsters whose faction, water state, fish population and birth date
/// differ from the defaults of their species.
TEST_CASE_METHOD(native_saves, "rusty_twilight_ecology", "[.][crt_native_ecology]") {
    prepare("CRT Warden", point(8, 8));
    set_time(calendar::turn_zero + 2_days + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    const auto origin = get_avatar().bub_pos();
    const auto roll = rng_scope{2654435761U};
    for (const auto& p : here.points_in_rectangle(origin + point(6, -3), origin + point(12, 3))) {
        here.ter_set(p, ter_id("t_water_dp"));
        here.furn_set(p, furn_id("f_null"));
    }
    const auto place = [&](const std::string& id, const point& offset) -> monster& {
        auto* const m = g->place_critter_at(mtype_id(id), origin + offset);
        REQUIRE(m != nullptr);
        m->set_moves(0);
        return *m;
    };
    auto& turncoat = place("mon_zombie", point(2, 0));
    turncoat.faction = mfaction_str_id("player");
    auto& wild = place("mon_dog", point(-2, 0));
    wild.faction = mfaction_str_id("zombie");
    auto& fish = place("mon_fish_medium", point(8, 0));
    fish.set_underwater(true);
    fish.fish_population = 17;
    auto& surface = place("mon_fish_trout", point(9, 2));
    surface.set_underwater(false);
    surface.fish_population = 3;
    auto& hen = place("mon_chicken", point(0, 2));
    auto& probe = place("mon_chicken", point(0, 3));
    probe.try_reproduce();
    const auto interval = time_point::from_turn(birth_date(probe)) - calendar::turn;
    WARN("chicken interval " << to_turns<int>(interval) << " turns");
    CHECK(interval == 5_days);
    g->remove_zombie(probe);
    set_birth(hen, interval, calendar::turn + 3_days + 5_turns);
    auto& overdue = place("mon_chicken", point(0, -2));
    set_birth(overdue, interval, calendar::turn - 1_turns);
    auto& fresh = place("mon_dog", point(2, 2));
    REQUIRE(birth_date(fresh) == -1);

    const auto all =
        std::vector<monster*>{&turncoat, &wild, &fish, &surface, &hen, &overdue, &fresh};
    for (const auto* const m : all) { describe("saved", *m); }
    here.build_map_cache(0);
    capture("ecology");

    CHECK(fish.is_underwater());
    CHECK_FALSE(surface.is_underwater());
    WARN("turncoat attitude to survivor "
         << static_cast<int>(turncoat.attitude(&get_avatar())) << ", turncoat to wild "
         << static_cast<int>(turncoat.attitude_to(wild)));

    calendar::turn += 1_turns;
    for (auto* const m : all) {
        if (m->type->baby_timer) {
            m->try_reproduce();
            describe("after try_reproduce", *m);
        }
    }
    CHECK(fish.fish_population == 17);
    CHECK(birth_date(hen) == to_turn<int>(calendar::turn - 1_turns + 3_days + 5_turns));
    CHECK(birth_date(overdue) == to_turn<int>(calendar::turn - 2_turns + 5_days));
    capture("ecology_after");

    calendar::turn += 4_days;
    {
        const auto again = rng_scope{2654435761U};
        hen.try_reproduce();
    }
    describe("after 4 days", hen);
    CHECK(birth_date(hen) == 907205);
    capture("ecology_later");
}

} // namespace
#endif
