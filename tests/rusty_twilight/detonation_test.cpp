#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "explosion_queue.h"
#    include "game.h"
#    include "item.h"
#    include "map/field_type.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "skill.h"
#    include "type_id.h"

#    include <array>
#    include <string>

namespace {

using crt_test::native_saves;

/// Measure each blast on four stationary, unarmored zombies. A fifth
/// target stands behind a wall at the same distance as the second one.
/// Save before and after so CRT can repeat the hit with the BN files gone.
TEST_CASE_METHOD(native_saves, "rusty_twilight_death_blasts", "[.][crt_native_death_blasts]") {
    prepare("CRT Pressure", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    disable_mapgen = false;
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto center = origin + point_east;
    const auto shelter = center + point(0, -2);
    REQUIRE_FALSE(who.wield(item::spawn("nodachi")));
    who.set_skill_level(skill_id("melee"), 10);
    who.set_skill_level(skill_id("cutting"), 10);
    struct sample {
        std::string stage;
        std::string source;
        std::array<int, 4> damage;
    };
    const auto cases = std::array{
        sample{.stage = "cleaner", .source = "mon_hazmatbot", .damage = {30, 15, 15, 0}},
        sample{.stage = "raptor", .source = "mon_spawn_raptor_unstable", .damage = {10, 5, 0, 0}},
        sample{.stage = "tank", .source = "mon_uafv_xm246e1", .damage = {50, 25, 25, 0}},
        sample{.stage = "light", .source = "mon_turret_searchlight", .damage = {20, 10, 0, 0}}};
    const auto place = [&](const std::string& id, const auto& p) -> monster& {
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
        who.clear_effects();
        who.set_pain(0);
        who.healall(1000);
        who.set_stamina(who.get_stamina_max());
        for (const auto& p : here.points_in_radius(center, 15)) {
            if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
            here.i_clear(p);
            here.ter_set(p, ter_id(p == center + point_north ? "t_wall" : "t_dirt"));
            here.furn_set(p, furn_id("f_null"));
        }
        const auto roll = rng_scope{2654435761U};
        auto& source = place(row.source, center);
        source.set_hp(1);
        for (auto d = 1; d <= 4; ++d) {
            REQUIRE(place("mon_zombie", center + point(d, 0)).get_hp() == 80);
        }
        REQUIRE(place("mon_zombie", shelter).get_hp() == 80);
        here.build_map_cache(0);
        capture(row.stage + "_alive");
        {
            const auto death_roll = rng_scope{2654435761U};
            source.set_hp(-7);
            source.die(&who);
            explosion_handler::get_explosion_queue().execute();
            g->cleanup_dead();
        }
        REQUIRE(g->critter_at<monster>(center) == nullptr);
        REQUIRE(here.get_field_intensity(center, fd_smoke) > 0);
        for (auto d = 1; d <= 4; ++d) {
            const auto* const target = g->critter_at<monster>(center + point(d, 0));
            REQUIRE(target != nullptr);
            CHECK(80 - target->get_hp() == row.damage[d - 1]);
        }
        const auto* const protected_target = g->critter_at<monster>(shelter);
        REQUIRE(protected_target != nullptr);
        const auto breach = row.stage == "tank";
        CHECK(protected_target->get_hp() == (breach ? 55 : 80));
        CHECK(here.ter(center + point_north) == ter_id(breach ? "t_rock_floor_no_roof" : "t_wall"));
        capture(row.stage);
    }
}

/// Record both outcomes of the burner's ignition check. A gasoline
/// zombie already on fire releases a larger field and leaves no body.
TEST_CASE_METHOD(native_saves, "rusty_twilight_death_fire", "[.][crt_native_death_fire]") {
    prepare("CRT Ignition", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    disable_mapgen = false;
    auto& here = get_map();
    auto& who = get_avatar();
    const auto center = who.bub_pos() + point_east;
    REQUIRE_FALSE(who.wield(item::spawn("nodachi")));
    who.set_skill_level(skill_id("melee"), 10);
    who.set_skill_level(skill_id("cutting"), 10);
    struct sample {
        std::string stage;
        bool gasoline = false;
        bool burning = false;
        bool ignites = false;
    };
    const auto cases = std::array{
        sample{.stage = "fuel", .gasoline = true},
        sample{.stage = "spark", .gasoline = true, .ignites = true},
        sample{.stage = "fuel_lit", .gasoline = true, .burning = true, .ignites = true},
        sample{.stage = "burner"},
        sample{.stage = "fizzle", .burning = true},
        sample{.stage = "flash", .burning = true, .ignites = true}};
    for (const auto& row : cases) {
        CAPTURE(row.stage);
        clear_fields(0);
        for (const auto& p : here.points_in_radius(center, 9)) {
            here.i_clear(p);
            here.ter_set(p, ter_id("t_dirt"));
            here.furn_set(p, furn_id("f_null"));
        }
        const auto roll = rng_scope{2654435761U};
        auto* const m = g->place_critter_at(
            mtype_id(row.gasoline ? "mon_gas_zombie" : "mon_zombie_flamer"), center);
        REQUIRE(m != nullptr);
        m->no_extra_death_drops = true;
        m->set_moves(0);
        m->add_effect(efftype_id("stunned"), 60_turns);
        if (row.burning) { m->add_effect(efftype_id("onfire"), 10_turns); }
        REQUIRE(m->has_effect(efftype_id("onfire")) == row.burning);
        m->set_hp(1);
        here.build_map_cache(0);
        capture(row.stage + "_alive");
        {
            const auto death_roll = rng_scope{
                row.stage == "flash" || row.stage == "spark" ? 57392738U : 2654435761U};
            m->set_hp(-7);
            m->die(&who);
            g->cleanup_dead();
        }
        auto heat = 0;
        for (const auto& p : here.points_in_radius(center, 9)) {
            heat += here.get_field_intensity(p, fd_fire);
        }
        CHECK((heat > 0) == row.ignites);
        if (row.ignites && !row.burning) {
            CHECK(heat == 1);
            CHECK(here.get_field_intensity(center, fd_fire) == 1);
        } else if (row.ignites) {
            CHECK(here.get_field_intensity(center, fd_fire) == 3);
            if (row.gasoline) {
                CHECK(heat > 60);
            } else {
                CHECK(heat == 15);
            }
        }
        const auto stack = here.i_at(center);
        const auto body = !row.gasoline && !row.ignites;
        REQUIRE(stack.size() == (body ? 1 : 0));
        if (body) { CHECK((*stack.begin())->is_corpse()); }
        capture(row.stage);
    }
}

} // namespace
#endif
