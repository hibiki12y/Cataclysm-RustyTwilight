#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../options_helpers.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "explosion_queue.h"
#    include "game.h"
#    include "item.h"
#    include "map/field_type.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "sounds.h"
#    include "type_id.h"

#    include <cstdlib>
#    include <iostream>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

struct flash_target {
    std::string id;
    point offset;
};

struct flash_scene {
    std::string stage;
    std::string bomb;
    point at;
    std::vector<point> walls = {};
    std::vector<std::string> worn = {};
    std::vector<flash_target> targets = {};
    bool old_smoke = false;
};

auto print_flash_effects(const Creature& c) -> void {
    for (const auto& [id, parts] : c.get_effects()) {
        for (const auto& [bp, e] : parts) {
            if (e.is_removed()) { continue; }
            std::cout << " " << id.str() << "(" << to_turns<int>(e.get_duration()) << "s,"
                      << e.get_intensity() << ")";
        }
    }
}

/// Set off flashbangs and gas bombs on open ground at noon. Zombies, robots and
/// a blob stand at fixed distances, some behind walls, and the survivor wears
/// different protection. Each scene saves the lit bomb with its last charge and
/// the world right after it went off.
TEST_CASE_METHOD(native_saves, "rusty_twilight_flash_and_gas", "[.][crt_native_flash_and_gas]") {
    prepare("CRT Flash", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    const auto circle = override_option("CIRCLEDIST", "true");
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto robots = std::vector<flash_target>{
        {"mon_zombie", point(2, 0)},     {"mon_zombie", point(4, 0)}, {"mon_zombie", point(5, 0)},
        {"mon_zombie", point(8, 0)},     {"mon_zombie", point(9, 0)}, {"mon_zombie", point(0, -4)},
        {"mon_zombie", point(0, -9)},    {"mon_eyebot", point(0, 2)}, {"mon_blob", point(1, 2)},
        {"mon_skitterbot", point(-1, 2)}};
    const auto scenes = std::vector<flash_scene>{
        {.stage = "flash_near",
         .bomb = "flashbang_act",
         .at = point(3, 0),
         .walls = {point(-1, -2), point(0, -2), point(1, -2)},
         .targets = robots},
        {.stage = "flash_wall",
         .bomb = "flashbang_act",
         .at = point(3, 0),
         .walls = {point(-2, -1), point(-2, 0), point(-2, 1)}},
        {.stage = "flash_far", .bomb = "flashbang_act", .at = point(8, 0)},
        {.stage = "flash_goggles",
         .bomb = "flashbang_act",
         .at = point(8, 0),
         .worn = {"goggles_welding"}},
        {.stage = "flash_plugs", .bomb = "flashbang_act", .at = point(2, 0), .worn = {"ear_plugs"}},
        {.stage = "flash_plugs_goggles",
         .bomb = "flashbang_act",
         .at = point(2, 0),
         .worn = {"ear_plugs", "goggles_welding"}},
        {.stage = "gas_tear",
         .bomb = "tear_gas_payload_act",
         .at = point(6, 0),
         .walls = {point(1, -1), point(1, 0), point(0, -1)}},
        {.stage = "gas_toxic", .bomb = "gasbomb_makeshift_act", .at = point(9, 0)},
        {.stage = "gas_smoke",
         .bomb = "tool_rocket_candy_act",
         .at = point(6, 0),
         .old_smoke = true}};
    for (const auto& scene : scenes) {
        CAPTURE(scene.stage);
        const auto center = origin + scene.at;
        clear_fields(0);
        who.setpos(origin);
        for (auto pass = 0; pass < 2; ++pass) {
            who.clear_effects();
            who.process_effects();
        }
        who.set_pain(0);
        who.healall(1000);
        while (who.takeoff(who.i_at(-2))) {}
        who.inv_clear();
        for (const auto& id : scene.worn) { REQUIRE_FALSE(who.wear_item(item::spawn(id), false)); }
        for (const auto& p : here.points_in_radius(center, 16)) {
            if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
            here.i_clear(p);
            here.ter_set(p, ter_id("t_dirt"));
            here.furn_set(p, furn_id("f_null"));
        }
        // Gas scenes place the walls next to the bomb, flash scenes as listed.
        const auto wall_base = center;
        for (const auto& offset : scene.walls) {
            here.ter_set(wall_base + offset, ter_id("t_wall"));
        }
        auto bodies = std::vector<monster*>{};
        for (const auto& t : scene.targets) {
            auto* const m = g->place_critter_at(mtype_id(t.id), center + t.offset);
            REQUIRE(m != nullptr);
            m->no_extra_death_drops = true;
            m->set_moves(0);
            bodies.push_back(m);
        }
        if (scene.old_smoke) { here.add_field(center + point_east, fd_smoke, 1); }
        auto bomb = item::spawn(scene.bomb);
        bomb->charges = 1;
        bomb->activate();
        here.add_item(center, std::move(bomb));
        here.build_map_cache(0);
        capture(scene.stage + "_before");

        const auto roll = rng_scope{2654435761U};
        auto turns = 0;
        auto lit = true;
        while (lit && turns < 6) {
            calendar::turn += 1_turns;
            ++turns;
            here.process_items();
            explosion_handler::get_explosion_queue().execute();
            lit = false;
            for (const auto* const it : here.i_at(center)) {
                lit = lit || it->typeId() == itype_id(scene.bomb);
            }
        }
        REQUIRE_FALSE(lit);
        std::cout << "MEASURE flash " << scene.stage << " after_turns " << turns << " bomb_at "
                  << scene.at.x << "," << scene.at.y << " survivor";
        print_flash_effects(who);
        std::cout << std::endl;
        // The game fills in how far each sound carries before the survivor hears it.
        here.batch_flood_fill_sounds();
        sounds::process_sound_markers(&who);
        std::cout << "MEASURE flash " << scene.stage << " survivor_after_sound";
        print_flash_effects(who);
        std::cout << std::endl;
        for (auto i = size_t{0}; i < bodies.size(); ++i) {
            std::cout << "MEASURE flash " << scene.stage << " " << scene.targets[i].id << " offset "
                      << scene.targets[i].offset.x << "," << scene.targets[i].offset.y << " hp "
                      << bodies[i]->get_hp() << "/" << bodies[i]->get_hp_max();
            print_flash_effects(*bodies[i]);
            std::cout << std::endl;
        }
        for (const auto& type : {fd_tear_gas, fd_toxic_gas, fd_smoke}) {
            auto tiles = 0;
            auto total = 0;
            auto low = 99;
            auto high = 0;
            auto reach = 0;
            for (const auto& p : here.points_in_radius(center, 16)) {
                const auto n = here.get_field_intensity(p, type);
                if (n == 0) { continue; }
                ++tiles;
                total += n;
                low = std::min(low, n);
                high = std::max(high, n);
                reach = std::max(
                    {reach, std::abs(p.x() - center.x()), std::abs(p.y() - center.y())});
            }
            if (tiles == 0) { continue; }
            std::cout << "MEASURE flash " << scene.stage << " field " << type.id().str()
                      << " tiles " << tiles << " total " << total << " min " << low << " max "
                      << high << " reach " << reach;
            if (scene.old_smoke) {
                std::cout << " old_square " << here.get_field_intensity(center + point_east, type);
            }
            std::cout << std::endl;
        }
        std::cout << "MEASURE flash " << scene.stage << " items_left";
        for (const auto* const it : here.i_at(center)) { std::cout << " " << it->typeId().str(); }
        std::cout << std::endl;
        capture(scene.stage);
    }
}

} // namespace
#endif
