#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "map/field_type.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "game/monfaction.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "sounds.h"
#    include "type_id.h"

#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto onfire = efftype_id("onfire");
const auto corroding = efftype_id("corroding");

auto place(const std::string& id, const tripoint_bub_ms& p) -> monster& {
    auto* const m = g->place_critter_at(mtype_id(id), p);
    REQUIRE(m != nullptr);
    m->set_moves(0);
    return *m;
}

auto tell(const std::string& stage, const monster& m) -> void {
    WARN(
        stage << " " << m.type->id.str() << " hp " << m.get_hp() << "/" << m.get_hp_max()
              << " anger " << m.anger << " morale " << m.morale);
}

/// Apply one damage of the survivor as a blow does: apply_damage, then on_hit.
auto strike(monster& m, const int damage) -> void {
    auto& who = get_avatar();
    const auto torso = bodypart_id("torso");
    m.apply_damage(&who, torso, damage);
    m.on_hit(&who, torso, nullptr, false);
}

/// Clear the field, so that no case sees the monsters of the case before it.
auto reset_room() -> void {
    auto& here = get_map();
    const auto origin = get_avatar().bub_pos();
    g->clear_zombies();
    clear_fields(0);
    for (const auto& p : here.points_in_radius(origin, 14)) {
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
        here.i_clear(p);
    }
    here.invalidate_map_cache(0);
    here.build_map_cache(0);
}

/// Cause each anger and fear trigger and each kind of healing with the real BN code. Each case
/// logs anger, morale and health and saves the world for the CRT import.
TEST_CASE_METHOD(native_saves, "rusty_twilight_monster_mood", "[.][crt_native_monster_mood]") {
    prepare("CRT Mood", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto at = [&](const int x, const int y) { return origin + point(x, y); };
    const auto roll = rng_scope{2654435761U};
    const auto sight = [&]() {
        here.invalidate_map_cache(0);
        here.build_map_cache(0);
    };
    const auto save_stage = [&](const std::string& stage) {
        sight();
        for (auto& m : g->all_monsters()) { tell(stage, m); }
        capture(stage);
    };

    {
        reset_room();
        auto& hit = place("mon_goose_canadian", at(3, 0));
        auto& near = place("mon_goose_canadian", at(3, 2));
        for (auto y = -5; y <= -3; ++y) { here.ter_set(at(6, y), ter_id("t_wall")); }
        for (auto x = 6; x <= 9; ++x) { here.ter_set(at(x, -3), ter_id("t_wall")); }
        for (auto x = 6; x <= 9; ++x) { here.ter_set(at(x, -5), ter_id("t_wall")); }
        here.ter_set(at(9, -4), ter_id("t_wall"));
        auto& hidden = place("mon_goose_canadian", at(7, -4));
        sight();
        REQUIRE(near.sees(hit));
        REQUIRE_FALSE(hidden.sees(hit));
        save_stage("goose_before");
        strike(hit, 10);
        CHECK(hidden.anger == hidden.type->agro);
        save_stage("goose_hit");
    }
    {
        reset_room();
        auto& struck = place("mon_cat", at(3, 0));
        place("mon_cat", at(3, 2));
        auto& moose = place("mon_moose", at(-4, 0));
        auto& cow = place("mon_cow", at(0, 5));
        save_stage("beasts_before");
        strike(struck, 1);
        strike(moose, 15);
        strike(cow, 10);
        save_stage("beasts_hit");
    }
    {
        reset_room();
        auto& victim = place("mon_wolf", at(3, 0));
        place("mon_wolf", at(3, 2));
        save_stage("wolf_before");
        victim.apply_damage(&who, bodypart_id("torso"), 1000);
        victim.die(&who);
        g->cleanup_dead();
        save_stage("wolf_died");
    }
    {
        reset_room();
        auto& bot = place("mon_chickenbot", at(3, 0));
        save_stage("memory_before");
        strike(bot, 30);
        const auto player_side = mfaction_str_id("player").id();
        WARN(
            "faction anger of " << player_side.id().str() << " is "
                                << bot.get_faction_anger(player_side));
        save_stage("memory_hit");
    }
    {
        reset_room();
        auto& rabbit = place("mon_rabbit", at(5, 0));
        save_stage("sound_before");
        const auto event = sound_event{.origin = at(1, 0)};
        rabbit.hear_sound(event, 6500, 4000, false, false);
        WARN(
            "sound wandf " << rabbit.wandf << " wander " << rabbit.wander_pos.x() - origin.x() << ","
                           << rabbit.wander_pos.y() - origin.y());
        save_stage("sound_heard");
    }
    {
        reset_room();
        auto& guard = place("mon_wasp_guard", at(4, 0));
        save_stage("fire_before");
        here.add_field(at(6, 0), fd_fire, 3);
        REQUIRE(here.get_field_intensity(at(6, 0), fd_fire) == 3);
        guard.process_triggers();
        save_stage("fire_seen");
    }
    {
        reset_room();
        struct patient {
            std::string stage;
            std::string id;
            int burn = 0;
            int acid = 0;
            int hp = 1;
        };
        const auto patients = std::vector<patient>{
            {.stage = "shoggoth", .id = "mon_shoggoth"},
            {.stage = "nemesis", .id = "mon_zombie_nemesis"},
            {.stage = "burn1", .id = "mon_shoggoth", .burn = 1},
            {.stage = "burn5", .id = "mon_shoggoth", .burn = 5},
            {.stage = "burn10", .id = "mon_shoggoth", .burn = 10},
            {.stage = "burn15", .id = "mon_shoggoth", .burn = 15},
            {.stage = "acid", .id = "mon_sludge_crawler", .acid = 10},
            {.stage = "radiation", .id = "mon_zombie_radiation_2", .hp = 20},
            // Flesh keeps burning, so these show the weaker healing while the flames hurt.
            {.stage = "molerat", .id = "mon_nakedmolerat_giant", .hp = 100},
            {.stage = "molerat_burn", .id = "mon_nakedmolerat_giant", .burn = 4, .hp = 100},
            {.stage = "molerat_acid",
             .id = "mon_nakedmolerat_giant",
             .burn = 4,
             .acid = 10,
             .hp = 100}};
        auto i = 0;
        for (const auto& p : patients) {
            reset_room();
            auto& m = place(p.id, at(5, i++ % 7 - 3));
            m.set_hp(p.hp);
            save_stage("heal_" + p.stage + "_00");
            if (p.burn > 0) { m.add_effect(onfire, time_duration::from_turns(p.burn)); }
            if (p.acid > 0) { m.add_effect(corroding, time_duration::from_turns(p.acid)); }
            if (p.burn > 0) {
                WARN(p.stage << " onfire intensity " << m.get_effect_int(onfire));
            }
            if (p.acid > 0) {
                WARN(p.stage << " corroding intensity " << m.get_effect_int(corroding));
            }
            for (auto turn = 1; turn <= 20; ++turn) {
                calendar::turn += 1_turns;
                const auto before = m.get_hp();
                const auto fire =
                    m.has_effect(onfire) ? m.get_effect_int(onfire) : 0;
                m.process_turn();
                m.set_moves(0);
                WARN(p.stage << " turn " << turn << " fire before " << fire << " hp before " << before);
                WARN(
                    p.stage << " turn " << turn << " hp " << m.get_hp() << " anger " << m.anger
                            << " morale " << m.morale);
                if (turn == 1 || turn == 2 || turn == 5 || turn == 20) {
                    const auto two = turn < 10 ? "0" + std::to_string(turn) : std::to_string(turn);
                    save_stage("heal_" + p.stage + "_" + two);
                }
            }
        }
    }
    {
        // Darkness: the same wounded darkman under five skies and under a roof.
        struct light {
            std::string stage;
            time_duration time;
            bool roof;
        };
        const auto lights = std::vector<light>{
            {.stage = "midnight", .time = 0_hours, .roof = true},
            {.stage = "dawn", .time = 6_hours, .roof = true},
            {.stage = "morning", .time = 7_hours, .roof = true},
            {.stage = "noon_roofed", .time = 12_hours, .roof = true},
            {.stage = "noon", .time = 12_hours, .roof = false}};
        // A SUNDEATH monster refuses a sunlit square, so place it at night and set the time then.
        for (const auto& l : lights) {
            reset_room();
            set_time(calendar::turn_zero + 1_days);
            sight();
            auto& m = place("mon_darkman", at(5, 0));
            m.set_hp(400);
            set_time(calendar::turn_zero + 1_days + l.time);
            if (l.roof) {
                for (const auto& p : here.points_in_radius(at(5, 0), 4)) {
                    here.ter_set(p + tripoint_above, ter_id("t_flat_roof"));
                }
            }
            sight();
            save_stage("dark_" + l.stage + "_00");
            for (auto turn = 1; turn <= 10; ++turn) {
                const auto before = m.get_hp();
                m.process_turn();
                m.set_moves(0);
                WARN(
                    "dark " << l.stage << " turn " << turn << " light "
                            << here.ambient_light_at(m.bub_pos()) << " hp " << before << " -> "
                            << m.get_hp());
            }
            save_stage("dark_" + l.stage + "_10");
            for (const auto& p : here.points_in_radius(at(5, 0), 4)) {
                here.ter_set(p + tripoint_above, ter_id("t_open_air"));
            }
        }
        set_time(calendar::turn_zero + 1_days + 12_hours);
    }
    {
        struct away {
            std::string stage;
            int turns;
            int anger;
        };
        const auto spans = std::vector<away>{
            {.stage = "away100", .turns = 100, .anger = 25},
            {.stage = "away200", .turns = 200, .anger = 7},
            {.stage = "away400", .turns = 400, .anger = 0}};
        for (const auto& s : spans) {
            reset_room();
            auto& goose = place("mon_goose_canadian", at(4, 0));
            goose.anger = 50;
            goose.set_hp(1);
            save_stage(s.stage + "_before");
            goose.batch_turns(s.turns);
            WARN(s.stage << " anger " << goose.anger << " hp " << goose.get_hp());
            CHECK(goose.anger == s.anger);
            save_stage(s.stage);
        }
    }
}

} // namespace
#endif
