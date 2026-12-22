#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "event/kill_tracker.h"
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
using crt_test::use_real_mapgen;

/// Measure each blast on four stationary, unarmored zombies. A fifth
/// target stands behind a wall at the same distance as the second one.
/// Save before and after so CRT can repeat the hit with the BN files gone.
TEST_CASE_METHOD(native_saves, "rusty_twilight_death_blasts", "[.][crt_native_death_blasts]") {
    prepare("CRT Pressure", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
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
    use_real_mapgen();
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

/// Empty the ground around the blast and give the survivor full health,
/// so one stage never carries damage or items over from the stage before it.
auto clear_yard(const tripoint_bub_ms& origin, const tripoint_bub_ms& center) -> void {
    auto& here = get_map();
    auto& who = get_avatar();
    clear_fields(0);
    who.setpos(origin);
    who.clear_effects();
    who.set_pain(0);
    who.healall(1000);
    who.set_stamina(who.get_stamina_max());
    for (const auto& p : here.points_in_radius(center, 15)) {
        if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
        here.i_clear(p);
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
    }
}

/// Place a creature that drops no random loot and has no moves to spend.
auto place_idle(const std::string& id, const tripoint_bub_ms& p) -> monster& {
    auto* const m = g->place_critter_at(mtype_id(id), p);
    REQUIRE(m != nullptr);
    m->no_extra_death_drops = true;
    m->set_moves(0);
    return *m;
}

/// Land the survivor's killing blow and finish every blast that it starts.
auto slay(monster& m) -> void {
    const auto roll = rng_scope{2654435761U};
    m.set_hp(-7);
    m.die(&get_avatar());
    explosion_handler::get_explosion_queue().execute();
    g->cleanup_dead();
}

/// Bash armor stops a blast almost in full, because the 0.4 of the blast is
/// flat penetration and not a multiplier. Put targets with 11, 24 and 41 armor
/// one and two steps from a 30-damage and a 50-damage blast, and compare the
/// health that they lose. The fraction left after armor is cut off.
TEST_CASE_METHOD(native_saves, "rusty_twilight_death_armor", "[.][crt_native_death_armor]") {
    prepare("CRT Plates", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto center = origin + point_east;
    REQUIRE_FALSE(who.wield(item::spawn("nodachi")));
    who.set_skill_level(skill_id("melee"), 10);
    who.set_skill_level(skill_id("cutting"), 10);
    struct target {
        std::string id;
        point offset;
        int armor;
    };
    const auto targets = std::array{
        target{.id = "mon_zombie_soldier", .offset = point(1, 0), .armor = 11},
        target{.id = "mon_zombie_soldier", .offset = point(2, 0), .armor = 11},
        target{.id = "mon_zombie_kevlar_1", .offset = point(0, 1), .armor = 24},
        target{.id = "mon_zombie_kevlar_1", .offset = point(0, 2), .armor = 24},
        target{.id = "mon_zombie_armored", .offset = point(0, -1), .armor = 41},
        target{.id = "mon_zombie_armored", .offset = point(0, -2), .armor = 41}};
    struct sample {
        std::string stage;
        std::string source;
        std::array<int, 6> damage;
    };
    const auto cases = std::array{
        sample{.stage = "plates", .source = "mon_hazmatbot", .damage = {19, 4, 6, 0, 0, 0}},
        sample{.stage = "siege", .source = "mon_uafv_xm246e1", .damage = {39, 14, 26, 1, 9, 0}}};
    for (const auto& row : cases) {
        CAPTURE(row.stage);
        clear_yard(origin, center);
        const auto roll = rng_scope{2654435761U};
        auto& source = place_idle(row.source, center);
        source.add_effect(efftype_id("stunned"), 60_turns);
        source.set_hp(1);
        for (const auto& t : targets) {
            auto& m = place_idle(t.id, center + t.offset);
            m.add_effect(efftype_id("stunned"), 60_turns);
            REQUIRE(m.get_hp() == m.get_hp_max());
            REQUIRE(m.get_armor_bash(bodypart_id("torso")) == t.armor);
        }
        get_map().build_map_cache(0);
        capture(row.stage + "_alive");
        slay(source);
        REQUIRE(g->critter_at<monster>(center) == nullptr);
        for (auto i = size_t{0}; i < targets.size(); ++i) {
            CAPTURE(targets[i].id, targets[i].offset);
            const auto* const m = g->critter_at<monster>(center + targets[i].offset);
            REQUIRE(m != nullptr);
            CHECK(m->get_hp_max() - m->get_hp() == row.damage[i]);
        }
        capture(row.stage);
    }
}

/// The blast of one cleaner bot kills a second one, two steps away, which then
/// explodes too. Zombies near one or both bots show that the waves add up. The
/// survivor gets the kill of the first bot only, because the first blast has
/// killed the second bot.
TEST_CASE_METHOD(native_saves, "rusty_twilight_death_chain", "[.][crt_native_death_chain]") {
    prepare("CRT Chain", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto center = origin + point_east;
    const auto bot = mtype_id("mon_hazmatbot");
    REQUIRE_FALSE(who.wield(item::spawn("nodachi")));
    who.set_skill_level(skill_id("melee"), 10);
    who.set_skill_level(skill_id("cutting"), 10);
    clear_yard(origin, center);
    const auto roll = rng_scope{2654435761U};
    auto& first = place_idle(bot.str(), center);
    auto& second = place_idle(bot.str(), center + point(2, 0));
    first.set_hp(1);
    // The first blast deals 15 here, and armor 10 leaves 5 of it.
    second.set_hp(5);
    struct target {
        int step;
        int damage;
    };
    const auto targets = std::array{
        target{.step = 1, .damage = 60},
        target{.step = 3, .damage = 45},
        target{.step = 4, .damage = 15},
        target{.step = 5, .damage = 15},
        target{.step = 6, .damage = 0}};
    for (const auto& t : targets) { place_idle("mon_zombie", center + point(t.step, 0)); }
    for (auto x = 0; x <= 6; ++x) {
        g->critter_at<monster>(center + point(x, 0))->add_effect(efftype_id("stunned"), 60_turns);
    }
    here.build_map_cache(0);
    capture("chain_alive");
    auto& kills = g->get_kill_tracker();
    const auto before = kills.kill_count(bot);
    slay(first);
    CHECK(kills.kill_count(bot) == before + 1);
    for (const auto x : {0, 2}) {
        CHECK(g->critter_at<monster>(center + point(x, 0)) == nullptr);
        CHECK(here.i_at(center + point(x, 0)).empty());
    }
    for (const auto& t : targets) {
        CAPTURE(t.step);
        const auto* const m = g->critter_at<monster>(center + point(t.step, 0));
        REQUIRE(m != nullptr);
        CHECK(80 - m->get_hp() == t.damage);
    }
    capture("chain");
}

/// A searchlight that has acted carries one processor for each lamp. Let it
/// act for some turns, put one more processor on its tile and destroy it. BN
/// drops the carried ones and then erases every processor on that tile. The
/// beam is read from the carried ones after the drop, so it never appears.
TEST_CASE_METHOD(native_saves, "rusty_twilight_death_beam", "[.][crt_native_death_beam]") {
    prepare("CRT Beam", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto center = origin + point_east;
    REQUIRE_FALSE(who.wield(item::spawn("nodachi")));
    who.set_skill_level(skill_id("melee"), 10);
    who.set_skill_level(skill_id("cutting"), 10);
    clear_yard(origin, center);
    const auto roll = rng_scope{2654435761U};
    auto& light = place_idle("mon_turret_searchlight", center);
    here.build_map_cache(0);
    REQUIRE(light.get_items().empty());
    for (auto n = 0; n < 5; ++n) {
        calendar::turn += 1_turns;
        light.process_items();
        light.process_turn();
        while (light.moves > 0 && !light.is_dead()) { light.move(); }
    }
    REQUIRE(light.get_items().size() == 3);
    for (const auto* const it : light.get_items()) {
        CHECK(it->typeId() == itype_id("processor"));
        CHECK(it->get_var("SL_POWER") != "OFF");
    }
    light.set_hp(1);
    here.add_item(center, item::spawn("processor"));
    REQUIRE(here.i_at(center).size() == 1);
    capture("beam_alive");
    slay(light);
    REQUIRE(g->critter_at<monster>(center) == nullptr);
    for (const auto& p : here.points_in_radius(center, 15)) {
        CHECK(here.i_at(p).empty());
        CHECK(here.get_field_intensity(p, fd_dazzling) == 0);
    }
    capture("beam");
    // A stronger blast from another bot leaves a processor on its tile, so
    // the searchlight's own death function removed the four above.
    clear_yard(origin, center);
    here.add_item(center, item::spawn("processor"));
    slay(place_idle("mon_hazmatbot", center));
    auto left = 0;
    for (const auto& p : here.points_in_radius(center, 15)) {
        for (const auto* const it : here.i_at(p)) { left += it->typeId() == itype_id("processor"); }
    }
    CHECK(left == 1);
}

/// Fire burns on the turn that starts it, on each turn of its duration and on
/// one more turn at duration 0. Save after each turn of a 4-turn fire to count
/// those 6 ticks. Armor against heat stops all damage and puts the fire out on
/// the first turn. A gasoline zombie at duration 0 is still on fire when it dies.
TEST_CASE_METHOD(native_saves, "rusty_twilight_burning", "[.][crt_native_burning]") {
    prepare("CRT Embers", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto center = origin + point_east;
    const auto onfire = efftype_id("onfire");
    REQUIRE_FALSE(who.wield(item::spawn("nodachi")));
    who.set_skill_level(skill_id("melee"), 10);
    who.set_skill_level(skill_id("cutting"), 10);
    const auto place = [&](const std::string& id) -> monster& {
        clear_yard(origin, center);
        auto& m = place_idle(id, center);
        m.add_effect(efftype_id("stunned"), 60_turns);
        here.build_map_cache(0);
        return m;
    };
    // game::monmove updates items, effects and then the field at its feet.
    const auto pass_turn = [&](monster& m) {
        calendar::turn += 1_turns;
        m.process_items();
        m.process_turn();
        here.creature_in_field(m);
        m.set_moves(0);
    };
    const auto roll = rng_scope{2654435761U};
    {
        auto& m = place("mon_zombie");
        auto health = m.get_hp();
        REQUIRE(health == 80);
        auto ticks = 0;
        const auto burn = [&]() {
            const auto damage = health - m.get_hp();
            CHECK(damage >= 5);
            CHECK(damage <= 10);
            health = m.get_hp();
            ++ticks;
        };
        m.add_effect(onfire, 4_turns);
        burn();
        for (auto left = 4; left >= 0; --left) {
            CAPTURE(left);
            REQUIRE(m.has_effect(onfire));
            CHECK(m.get_effect_dur(onfire) == 1_turns * left);
            capture("burn_" + std::to_string(left));
            pass_turn(m);
            burn();
        }
        CHECK_FALSE(m.has_effect(onfire));
        CHECK(ticks == 6);
        capture("burn_out");
        pass_turn(m);
        CHECK(m.get_hp() == health);
    }
    {
        auto& m = place("mon_zombie_armored");
        REQUIRE(m.get_armor_type(DT_HEAT, bodypart_id("torso")) == 12);
        m.add_effect(onfire, 4_turns);
        CHECK(m.get_effect_dur(onfire) == 4_turns);
        capture("smother_4");
        pass_turn(m);
        CHECK_FALSE(m.has_effect(onfire));
        CHECK(m.get_hp() == m.get_hp_max());
        capture("smother_out");
    }
    {
        auto& m = place("mon_gas_zombie");
        m.add_effect(onfire, 1_turns);
        pass_turn(m);
        REQUIRE(m.has_effect(onfire));
        REQUIRE(m.get_effect_dur(onfire) == 0_turns);
        m.set_hp(1);
        capture("ember_alive");
        slay(m);
        auto heat = 0;
        for (const auto& p : here.points_in_radius(center, 9)) {
            heat += here.get_field_intensity(p, fd_fire);
        }
        CHECK(here.get_field_intensity(center, fd_fire) == 3);
        CHECK(heat > 60);
        CHECK(here.i_at(center).empty());
        capture("ember");
    }
}

} // namespace
#endif
