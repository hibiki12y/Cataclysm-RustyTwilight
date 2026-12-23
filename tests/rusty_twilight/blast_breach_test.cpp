#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../options_helpers.h"
#    include "../player_helpers.h"
#    include "avatar.h"
#    include "game/bodypart.h"
#    include "calendar.h"
#    include "explosion.h"
#    include "explosion_queue.h"
#    include "game.h"
#    include "item.h"
#    include "itype.h"
#    include "iuse.h"
#    include "iuse_actor.h"
#    include "map/field_type.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "npc.h"
#    include "type_id.h"
#    include "vehicle/veh_type.h"
#    include "vehicle/vehicle.h"
#    include "vehicle/vehicle_part.h"
#    include "vehicle/vpart_range.h"

#    include <algorithm>
#    include <map>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Bare dirt around the blast and a healthy survivor far west of it.
auto breach_yard(const tripoint_bub_ms& away, const tripoint_bub_ms& center) -> void {
    auto& here = get_map();
    auto& who = get_avatar();
    clear_fields(0);
    who.setpos(away);
    who.clear_effects();
    who.set_pain(0);
    who.healall(1000);
    // Debris of an earlier stage can lie far outside the yard.
    for (const auto& p : here.points_in_radius(center, 45)) { here.i_clear(p); }
    for (const auto& p : here.points_in_radius(center, 15)) {
        if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
    }
}

auto idle(const std::string& id, const tripoint_bub_ms& p) -> monster& {
    auto* const m = g->place_critter_at(mtype_id(id), p);
    REQUIRE(m != nullptr);
    m->no_extra_death_drops = true;
    m->set_moves(0);
    m->add_effect(efftype_id("stunned"), 60_turns);
    return *m;
}

/// The blast of an armed explosive as BN defines it, without the thrown item itself.
auto set_off(const std::string& id, const tripoint_bub_ms& center) -> void {
    const auto roll = rng_scope{2654435761U};
    const auto* const use = itype_id(id)->get_use("explosion");
    REQUIRE(use != nullptr);
    const auto* const blast = dynamic_cast<const explosion_iuse*>(use->get_actor_ptr());
    REQUIRE(blast != nullptr);
    explosion_handler::explosion(center, blast->explosion, &get_avatar());
    explosion_handler::get_explosion_queue().execute();
    g->cleanup_dead();
}

/// Items per type far around the blast, because BN throws them out of the yard.
auto yard_items(const tripoint_bub_ms& center) -> std::string {
    auto& here = get_map();
    auto count = std::map<std::string, std::pair<int, int>>{};
    auto damaged = std::string{};
    for (const auto& p : here.points_in_radius(center, 45)) {
        for (const auto* const it : here.i_at(p)) {
            auto& row = count[it->typeId().str()];
            row.first += 1;
            row.second += it->count_by_charges() ? it->charges : 1;
            if (it->damage_level(4) > 0 || it->is_corpse()) {
                damaged += " " + it->typeId().str() + " damage "
                         + std::to_string(it->damage()) + "/" + std::to_string(it->max_damage());
            }
        }
    }
    auto out = std::string{};
    for (const auto& [id, n] : count) {
        out += id + " stacks " + std::to_string(n.first) + " count " + std::to_string(n.second)
             + "; ";
    }
    return out + damaged;
}

/// Set off the blasts of a grenade and of dynamite next to walls, a door, furniture, items, a
/// parked car and a resident, and save each scene before and after. CRT repeats the same blast.
/// Distances are in tiles from the center of the blast.
TEST_CASE_METHOD(native_saves, "rusty_twilight_blast_damage", "[.][crt_native_blast_damage]") {
    const auto flight = override_option("ITEM_DAMAGE_ON_FLYING_IMPACT", "false");
    prepare("CRT Blast", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto center = who.bub_pos() + point_east;
    const auto away = center + point(-13, 0);

    const auto terrain_at = [&](const point& d) { return here.ter(center + d).id().str(); };
    {
        breach_yard(away, center);
        here.ter_set(center + point(0, -1), ter_id("t_wall"));
        here.ter_set(center + point(0, 1), ter_id("t_door_c"));
        here.furn_set(center + point(1, 0), furn_id("f_bookcase"));
        auto& behind = idle("mon_zombie", center + point(0, -2));
        auto& soldier = idle("mon_zombie_soldier", center + point(-2, 0));
        here.build_map_cache(0);
        capture("grenade_alive");
        set_off("grenade_act", center);
        WARN(
            "grenade wall " << terrain_at(point(0, -1)) << " door " << terrain_at(point(0, 1))
                            << " bookcase furn " << here.furn(center + point(1, 0)).id().str()
                            << " zombie behind lost " << behind.get_hp_max() - behind.get_hp()
                            << " soldier at 2 lost " << soldier.get_hp_max() - soldier.get_hp()
                            << " items " << yard_items(center));
        CHECK(here.ter(center + point(0, -1)) == ter_id("t_rock_floor_no_roof"));
        CHECK(here.ter(center + point(0, 1)) == ter_id("t_rock_floor_no_roof"));
        CHECK(here.furn(center + point(1, 0)) == furn_id("f_null"));
        capture("grenade");
    }
    {
        breach_yard(away, center);
        for (const auto& d : {point(0, -1), point(3, 0), point(0, 4)}) {
            here.ter_set(center + d, ter_id("t_wall"));
        }
        here.build_map_cache(0);
        capture("dynamite_alive");
        set_off("dynamite_act", center);
        WARN(
            "dynamite wall1 " << terrain_at(point(0, -1)) << " wall3 " << terrain_at(point(3, 0))
                              << " wall4 " << terrain_at(point(0, 4)) << " dirt3 west "
                              << terrain_at(point(-3, 0)));
        for (auto r = 0; r <= 6; ++r) {
            WARN("dynamite dirt at " << r << " west " << terrain_at(point(-r, 0)));
        }
        CHECK(here.ter(center + point(0, -1)) != ter_id("t_wall"));
        CHECK(here.ter(center + point(3, 0)) != ter_id("t_wall"));
        CHECK(here.ter(center + point(0, 4)) == ter_id("t_wall"));
        capture("dynamite");
    }
    {
        breach_yard(away, center);
        const auto pile = center + point(1, 0);
        for (const auto* const id : {"nail", "bandages", "hammer", "usb_drive"}) {
            here.add_item(pile, item::spawn(id));
        }
        for (auto n = 0; n < 20; ++n) { here.add_item(pile, item::spawn("bottle_glass")); }
        here.add_item(
            center + point(-2, 0), item::make_corpse(mtype_id("mon_zombie"), calendar::turn));
        here.build_map_cache(0);
        capture("items_alive");
        const auto before = yard_items(center);
        set_off("dynamite_act", center);
        WARN("items before " << before << " after " << yard_items(center));
        capture("items");
    }
    {
        breach_yard(away, center);
        auto* car = here.add_vehicle(
            vproto_id("car"), center + point(5, 0), 0_degrees, 0, 0, false);
        REQUIRE(car != nullptr);
        const auto nearest = [&]() {
            auto best = 100;
            for (const auto& part : car->get_all_parts()) {
                const auto p = car->bub_part_location(part.part()) - center;
                best = std::min(best, std::max(std::abs(p.x()), std::abs(p.y())));
            }
            return best;
        };
        const auto shift = 1 - nearest();
        here.destroy_vehicle(car);
        car = here.add_vehicle(
            vproto_id("car"), center + point(5 + shift, 0), 0_degrees, 0, 0, false);
        REQUIRE(car != nullptr);
        REQUIRE(nearest() == 1);
        here.add_vehicle_to_cache(car);
        here.build_map_cache(0);
        auto before = std::vector<int>{};
        for (const auto& part : car->get_all_parts()) { before.push_back(part.part().hp()); }
        capture("vehicle_alive");
        set_off("grenade_act", center);
        auto index = size_t{0};
        auto lost = 0;
        for (const auto& part : car->get_all_parts()) {
            const auto was = before.at(index++);
            const auto now = part.part().hp();
            if (now == was) { continue; }
            lost += was - now;
            const auto p = car->bub_part_location(part.part()) - center;
            WARN(
                "vehicle part " << part.part().info().get_id().str() << " at " << p.x() << ","
                                << p.y() << " hp " << was << " to " << now);
        }
        WARN("vehicle pivot offset " << 5 + shift << " total lost " << lost);
        CHECK(lost > 0);
        capture("vehicle");
        here.destroy_vehicle(car);
    }
    {
        breach_yard(away, center);
        auto& resident = spawn_npc(center + point(0, 2), "test_talker");
        clear_character(resident, false);
        resident.setpos(center + point(0, 2));
        here.build_map_cache(0);
        const auto parts = {"head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"};
        auto before = std::map<std::string, int>{};
        for (const auto* const part : parts) {
            before[part] = resident.get_part_hp_cur(bodypart_id(part));
        }
        capture("resident_alive");
        set_off("grenade_act", center);
        for (const auto* const part : parts) {
            WARN(
                "resident " << part << " " << before[part] << " to "
                            << resident.get_part_hp_cur(bodypart_id(part)));
        }
        CHECK(resident.get_part_hp_cur(bodypart_id("torso")) < before["torso"]);
        capture("resident");
    }
}

} // namespace
#endif
