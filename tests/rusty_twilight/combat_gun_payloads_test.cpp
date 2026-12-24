#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "explosion_queue.h"
#    include "game.h"
#    include "item.h"
#    include "map/field.h"
#    include "map/field_type.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "mattack_actors.h"
#    include "monster.h"
#    include "monstergenerator.h"
#    include "mtype.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <array>
#    include <iostream>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Friendly monsters fire one gun attack each at idle zombies: buckshot, an explosive grenade,
/// a laser, an arrow and a thrown rock. Save before and after each attack, so CRT can compare
/// the ammunition of the shooter, the health of each zombie and the items on the ground. The
/// random seed is fixed. The test also lists every monster that declares a gun attack.
TEST_CASE_METHOD(native_saves, "rusty_twilight_gun_payloads", "[.][crt_native_gun_payloads]") {
    prepare("CRT Gunnery", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto declared = 0;
    for (const auto& type : MonsterGenerator::generator().get_all_mtypes()) {
        for (const auto& [name, attack] : type.special_attacks) {
            const auto* const gun = dynamic_cast<const gun_actor*>(attack.operator->());
            if (gun == nullptr) { continue; }
            ++declared;
            std::cout << "guns " << type.id.str() << " | " << name << " " << gun->gun_type.str()
                      << " ammo "
                      << (gun->ammo_types.empty() ? std::string("-") : gun->ammo_types.front().str())
                      << "\n";
        }
    }
    std::cout << "guns total " << declared << "\n";

    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto post = origin + point(0, 6);
    struct sample {
        std::string stage;
        std::string shooter;
        std::string ammo;
        int rounds = 0;
        int step = 0;
        int shots = 1;
        std::array<int, 4> health = {};
    };
    const auto cases = std::array{
        sample{"buckshot", "mon_turret_riot", "40x46mm_m576", 3, 5, 1, {0, 78, 66, 80}},
        sample{"flechette", "mon_turret_riot", "40x46mm_flechette", 3, 5, 1, {3, 80, 59, 80}},
        sample{"grenade", "mon_turret_riot", "40x46mm_m433", 3, 14, 1, {0, 0, 0, 20}},
        sample{"mark19", "mon_turret_mark19", "40x53mm_m430a1", 3, 14, 1, {0, 0, 0, 20}},
        sample{"laser", "mon_laserturret", "", 0, 8, 1, {47, 53, 80, 80}},
        sample{"arrow", "mon_mutant_elfa", "arrow_field_point_fletched", 3, 6, 1, {21, 80, 80, 80}},
        sample{"arrows", "mon_mutant_elfa", "arrow_field_point_fletched", 10, 6, 8, {0, 0, 0, 38}},
        sample{"rock", "mon_anomaly_boss_clone", "rock", 3, 6, 1, {58, 80, 80, 80}},
        sample{"scrap", "mon_zombie_technician_evolved_iron2", "", 0, 5, 1, {55, 70, 80, 80}}};
    for (const auto& row : cases) {
        CAPTURE(row.stage);
        clear_fields(0);
        for (auto x = -3; x <= 22; ++x) {
            for (auto y = 1; y <= 12; ++y) {
                const auto p = origin + point(x, y);
                if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
                here.i_clear(p);
                here.ter_set(p, ter_id("t_dirt"));
                here.furn_set(p, furn_id("f_null"));
            }
        }
        g->cleanup_dead();
        const auto roll = rng_scope{2654435761U};
        auto* const shooter = g->place_critter_at(mtype_id(row.shooter), post);
        REQUIRE(shooter != nullptr);
        shooter->friendly = -1;
        shooter->no_extra_death_drops = true;
        shooter->ammo.clear();
        if (!row.ammo.empty()) { shooter->ammo[itype_id(row.ammo)] = row.rounds; }
        auto zombies = std::vector<monster*>{};
        for (const auto& offset :
             {point(row.step, 0), point(row.step + 1, 0), point(row.step, 1),
              point(row.step + 2, -1)}) {
            auto* const z = g->place_critter_at(mtype_id("mon_zombie"), post + offset);
            REQUIRE(z != nullptr);
            z->no_extra_death_drops = true;
            z->set_moves(0);
            z->add_effect(efftype_id("stunned"), 600_turns);
            zombies.push_back(z);
        }
        here.build_map_cache(0);
        const auto positions = std::array{
            point(row.step, 0), point(row.step + 1, 0), point(row.step, 1),
            point(row.step + 2, -1)};
        const auto ammo_left = [&]() {
            return row.ammo.empty() ? 0 : shooter->ammo[itype_id(row.ammo)];
        };
        capture(row.stage + "_ready");
        const auto attack = shooter->type->special_attacks.find("gun");
        REQUIRE(attack != shooter->type->special_attacks.end());
        // The first call of a turret may only aim. Call until the gun has fired or cannot.
        auto calls = 0;
        const auto before = ammo_left();
        auto fired = false;
        auto done = 0;
        while (calls < 4 * row.shots && done < row.shots) {
            const auto shot_ammo = ammo_left();
            const auto moves = shooter->moves;
            const auto aimed = shooter->has_effect(efftype_id("targeted"));
            const auto acted = attack->second->call(*shooter);
            ++calls;
            explosion_handler::get_explosion_queue().execute();
            fired = ammo_left() != shot_ammo;
            if (row.ammo.empty()) {
                for (const auto* z : zombies) { fired = fired || z->is_dead() || z->get_hp() < 80; }
            }
            done += fired;
            std::cout << "shot " << row.stage << " | call " << calls << " acted " << acted
                      << " aimed_before " << aimed << " moves " << moves << " -> " << shooter->moves
                      << " fired " << fired << "\n";
        }
        std::cout << "shot " << row.stage << " | ammo " << before << " -> " << ammo_left() << "\n";
        for (auto i = size_t{0}; i < zombies.size(); ++i) {
            std::cout << "shot " << row.stage << " | zombie " << positions[i].x << ","
                      << positions[i].y << " hp "
                      << (zombies[i]->is_dead() ? 0 : zombies[i]->get_hp()) << " dead "
                      << zombies[i]->is_dead() << " carries";
            for (const auto* it : zombies[i]->get_items()) {
                std::cout << " " << it->typeId().str() << "x" << it->count();
            }
            std::cout << "\n";
        }
        for (auto x = -3; x <= 22; ++x) {
            for (auto y = 1; y <= 12; ++y) {
                const auto p = origin + point(x, y);
                for (const auto* it : here.i_at(p)) {
                    std::cout << "shot " << row.stage << " | item " << x << "," << y - 6 << " "
                              << it->typeId().str() << " count " << it->count() << "\n";
                }
                for (const auto& [type, field] : here.field_at(p)) {
                    std::cout << "shot " << row.stage << " | field " << x << "," << y - 6 << " "
                              << type.id().str() << " " << field.get_field_intensity() << "\n";
                }
            }
        }
        for (auto i = size_t{0}; i < zombies.size(); ++i) {
            CAPTURE(i);
            CHECK((zombies[i]->is_dead() ? 0 : zombies[i]->get_hp()) == row.health[i]);
        }
        for (const auto& [type, count] : shooter->ammo) {
            std::cout << "shot " << row.stage << " | shooter ammo '" << type.str() << "' " << count
                      << "\n";
        }
        if (!row.ammo.empty()) { CHECK(ammo_left() == before - done); }
        g->cleanup_dead();
        capture(row.stage);
    }
}

} // namespace
#endif
