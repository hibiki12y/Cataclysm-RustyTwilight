#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "coordinates.h"
#    include "debug.h"
#    include "explosion_queue.h"
#    include "game.h"
#    include "game/bodypart.h"
#    include "item.h"
#    include "json.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "ranged.h"
#    include "skill.h"
#    include "type_id.h"

#    include <array>
#    include <optional>
#    include <sstream>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Save lit dynamite on the ground, in the inventory and after a throw, with
/// its fuse new, almost burnt and gone. A fuse lasts charges + 1 - turns_active
/// more turns, wherever the stick is. Zombies 5 and 6 steps away lose 50 health
/// and those 7 steps away none, which shows where each blast was. The survivor
/// has 20 strength and lives through a blast in the hand. BN drops the charges
/// of a lit stick that it reads from a save, so that one explodes on the next
/// turn. The last stick is lit with no charges: BN lets that one explode on
/// two turns in a row.
TEST_CASE_METHOD(native_saves, "rusty_twilight_live_explosive", "[.][crt_native_live_explosive]") {
    prepare("CRT Fuse", point(12, 4));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    auto& blasts = explosion_handler::get_explosion_queue();
    // The loaded map moves with the survivor, so keep places as absolute positions.
    const auto afar = who.abs_pos();
    const auto center = afar + point(0, 9);
    const auto lit = itype_id("dynamite_act");
    const auto torso = bodypart_id("torso");
    who.str_max = 20;
    who.set_skill_level(skill_id("throw"), 10);
    who.recalc_hp();
    who.i_add(item::spawn("matches"));

    struct target {
        point offset;
        int damage;
        monster* body = nullptr;
    };
    auto targets = std::array{
        target{.offset = point(5, 0), .damage = 50}, target{.offset = point(6, 0), .damage = 50},
        target{.offset = point(7, 0), .damage = 0}, target{.offset = point(-7, 0), .damage = 0}};

    // Start each stage with an empty yard, new zombies and full health.
    const auto reset = [&](const tripoint_abs_ms& at) -> void {
        clear_fields(0);
        for (const auto& p : here.points_in_radius(abs_to_bub(center), 15)) {
            if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
            here.i_clear(p);
            here.ter_set(p, ter_id("t_dirt"));
            here.furn_set(p, furn_id("f_null"));
        }
        who.setpos(abs_to_bub(at));
        who.clear_effects();
        who.set_pain(0);
        who.healall(1000);
        who.set_stamina(who.get_stamina_max());
        for (auto& t : targets) {
            t.body = g->place_critter_at(mtype_id("mon_zombie"), abs_to_bub(center + t.offset));
            REQUIRE(t.body != nullptr);
            t.body->no_extra_death_drops = true;
            t.body->set_moves(0);
            t.body->add_effect(efftype_id("stunned"), 60_turns);
            REQUIRE(t.body->get_hp() == 80);
        }
    };
    const auto save = [&](const std::string& stage) -> void {
        who.set_moves(100);
        here.build_map_cache(0);
        capture(stage);
    };
    // Light the fuse as the player does. It takes one match and 20 charges.
    const auto light = [&]() -> item& {
        auto& stick = who.i_add(item::spawn("dynamite"));
        who.invoke_item(&stick, "transform", who.bub_pos());
        REQUIRE(stick.typeId() == lit);
        REQUIRE(stick.is_active());
        CHECK(stick.charges == 20);
        CHECK(stick.turns_active == 0);
        return stick;
    };
    // game::do_turn updates items on the map, then carried ones, then blasts.
    const auto pass_turn = [&]() -> int {
        calendar::turn += 1_turns;
        here.process_items();
        who.process_items();
        blasts.execute();
        const auto count = blasts.get_count();
        g->cleanup_dead();
        return count;
    };
    const auto burn = [&](const int turns) -> void {
        for (auto n = 0; n < turns; ++n) {
            CAPTURE(n);
            REQUIRE(pass_turn() == 0);
        }
    };
    const auto on_ground = [&]() -> std::vector<item*> {
        auto found = std::vector<item*>{};
        for (const auto& p : here.points_in_radius(abs_to_bub(center), 15)) {
            for (auto* const it : here.i_at(p)) {
                if (it->typeId() == lit) { found.push_back(it); }
            }
        }
        return found;
    };
    const auto carried = [&]() -> std::vector<item*> {
        return who.items_with([&](const item& it) { return it.typeId() == lit; });
    };
    const auto check_fuse = [&](const std::vector<item*>& sticks, const int charges) -> void {
        REQUIRE(sticks.size() == 1);
        CHECK(sticks.front()->is_active());
        CHECK(sticks.front()->charges == charges);
        CHECK(sticks.front()->turns_active == 1);
        // The fuse is in the charges. The general item timer is not used.
        CHECK(sticks.front()->get_counter() == 0);
    };
    const auto check_damage = [&]() -> void {
        for (const auto& t : targets) {
            CAPTURE(t.offset);
            CHECK(80 - t.body->get_hp() == t.damage);
        }
    };
    const auto check_spent = [&]() -> void {
        CHECK(on_ground().empty());
        CHECK(carried().empty());
        REQUIRE(pass_turn() == 0);
    };

    {
        const auto roll = rng_scope{2654435761U};
        reset(afar);
        here.add_item(abs_to_bub(center), light().detach());
        REQUIRE(on_ground().size() == 1);
        REQUIRE(carried().empty());
        save("ground_lit");
        burn(18);
        check_fuse(on_ground(), 3);
        save("ground_late");
        burn(2);
        check_fuse(on_ground(), 1);
        REQUIRE(pass_turn() == 1);
        check_damage();
        CHECK(who.get_part_hp_cur(torso) == who.get_part_hp_max(torso));
        check_spent();
        save("ground_out");
    }
    {
        const auto roll = rng_scope{2654435761U};
        reset(afar);
        here.add_item(abs_to_bub(center), light().detach());
        burn(18);
        check_fuse(on_ground(), 3);
        // Write the stick as a save does and read it back. The type has no maximum of charges, so
        // BN reports an error and takes the rest of the fuse away.
        auto output = std::ostringstream{};
        auto writer = JsonOut(output);
        const auto old = on_ground().front()->detach();
        old->serialize(writer);
        auto input = std::istringstream(output.str());
        auto parser = JsonIn(input);
        const auto error = capture_debugmsg_during([&]() {
            here.add_item(abs_to_bub(center), item::spawn(parser));
        });
        CHECK(error.contains("dynamite_act was loaded with charges, but can not have any"));
        check_fuse(on_ground(), 0);
        save("reloaded_lit");
        REQUIRE(pass_turn() == 1);
        check_damage();
        check_spent();
        save("reloaded_out");
    }
    {
        const auto roll = rng_scope{2654435761U};
        reset(center + point(-2, 0));
        light();
        save("carried_lit");
        burn(18);
        check_fuse(carried(), 3);
        save("carried_late");
        // A blast at the old position would hurt the western zombie instead.
        who.setpos(abs_to_bub(center));
        burn(2);
        check_fuse(carried(), 1);
        REQUIRE(pass_turn() == 1);
        check_damage();
        CHECK(who.get_part_hp_cur(torso) < who.get_part_hp_max(torso));
        REQUIRE_FALSE(who.is_dead_state());
        check_spent();
        save("carried_out");
    }
    {
        const auto roll = rng_scope{2654435761U};
        reset(afar);
        REQUIRE_FALSE(who.wield(light().detach()));
        burn(18);
        REQUIRE(who.primary_weapon().typeId() == lit);
        check_fuse(carried(), 3);
        save("thrown_held");
        ranged::throw_item(who, abs_to_bub(center), who.primary_weapon().detach(), std::nullopt);
        REQUIRE(carried().empty());
        check_fuse(on_ground(), 3);
        REQUIRE(on_ground().front()->abs_pos() == center);
        save("thrown_down");
        burn(2);
        check_fuse(on_ground(), 1);
        REQUIRE(pass_turn() == 1);
        check_damage();
        CHECK(who.get_part_hp_cur(torso) == who.get_part_hp_max(torso));
        check_spent();
        save("thrown_out");
    }
    {
        const auto roll = rng_scope{2654435761U};
        reset(center);
        auto& stick = who.i_add(item::spawn(lit));
        stick.charges = 0;
        stick.activate();
        REQUIRE(stick.turns_active == 0);
        save("zero_lit");
        // The first turn uses no charge, so BN does not remove the empty tool yet.
        // It explodes because it has no charges, and stays in the inventory.
        REQUIRE(pass_turn() == 1);
        check_damage();
        REQUIRE_FALSE(who.is_dead_state());
        check_fuse(carried(), 0);
        who.setpos(abs_to_bub(center));
        who.healall(1000);
        save("zero_once");
        REQUIRE(pass_turn() == 1);
        REQUIRE_FALSE(who.is_dead_state());
        for (const auto& t : targets) {
            CAPTURE(t.offset);
            const auto* const body = g->critter_at<monster>(abs_to_bub(center + t.offset));
            CHECK((body == nullptr) == (t.damage > 0));
        }
        check_spent();
        save("zero_out");
    }
}

} // namespace
#endif
