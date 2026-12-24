#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "effect.h"
#    include "explosion_queue.h"
#    include "game.h"
#    include "item.h"
#    include "map/field.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monattack.h"
#    include "monster.h"
#    include "monstergenerator.h"
#    include "mtype.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <map>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto countdown = efftype_id("countdown");

/// Empty a wide yard of creatures, items and fields and heal the survivor.
auto yard(const tripoint_bub_ms& origin) -> void {
    auto& here = get_map();
    auto& who = get_avatar();
    explosion_handler::get_explosion_queue().execute();
    g->cleanup_dead();
    who.setpos(origin);
    who.clear_effects();
    who.set_pain(0);
    who.healall(1000);
    for (auto& m : g->all_monsters()) { g->remove_zombie(m); }
    clear_fields(0);
    for (const auto& p :
         here.points_in_rectangle(origin + point(-12, -12), origin + point(62, 12))) {
        here.i_clear(p);
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
    }
    here.build_map_cache(0);
}

auto hostile(const std::string& id, const tripoint_bub_ms& p) -> monster& {
    auto* const m = g->place_critter_at(mtype_id(id), p);
    REQUIRE(m != nullptr);
    m->no_extra_death_drops = true;
    m->friendly = 0;
    m->anger = 100;
    m->aggro_character = true;
    m->set_dest(get_avatar().bub_pos());
    m->set_moves(0);
    return *m;
}

/// Every item on the ground near a tile, with its charges, as one line.
auto ground(const tripoint_bub_ms& center) -> std::string {
    auto out = std::string();
    for (const auto& p : get_map().points_in_radius(center, 4)) {
        for (const auto* const it : get_map().i_at(p)) {
            out += it->typeId().str() + " charges " + std::to_string(it->charges) + " active "
                 + std::to_string(it->is_active()) + " at " + std::to_string(p.x() - center.x())
                 + "," + std::to_string(p.y() - center.y()) + "; ";
        }
    }
    return out;
}

/// Record what each witness lost and which effects it got.
auto wounds(const std::string& stage, const tripoint_bub_ms& center) -> void {
    for (auto& m : g->all_monsters()) {
        auto effects = std::string();
        for (const auto* const name : {"stunned", "blind", "deaf", "emp", "onfire"}) {
            if (m.has_effect(efftype_id(name))) {
                effects += std::string(name) + "="
                         + std::to_string(to_turns<int>(m.get_effect_dur(efftype_id(name)))) + " ";
            }
        }
        WARN(stage << " witness " << m.type->id.str() << " at " << m.bub_pos().x() - center.x()
                   << "," << m.bub_pos().y() - center.y() << " lost " << m.get_hp_max() - m.get_hp()
                   << " " << effects);
    }
    auto fields = 0;
    for (const auto& p : get_map().points_in_radius(center, 8)) {
        for (const auto& f : get_map().field_at(p)) {
            fields++;
            static_cast<void>(f);
        }
    }
    WARN(stage << " field tiles " << fields << " ground " << ground(center));
}

/// Count down every KAMIKAZE declaration and every SUICIDE declaration, and save
/// the world before, during and after a few of the blasts.
TEST_CASE_METHOD(native_saves, "rusty_twilight_self_destruct", "[.][crt_native_self_destruct]") {
    prepare("CRT Sapper", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();

    auto kamikazes = std::vector<std::string>();
    auto suicides = std::vector<std::string>();
    for (const auto& type : MonsterGenerator::generator().get_all_mtypes()) {
        if (type.special_attacks.contains("KAMIKAZE")) {
            auto ammo = std::string();
            for (const auto& [id, n] : type.starting_ammo) {
                ammo += id.str() + " x" + std::to_string(n);
            }
            WARN("KAMIKAZE " << type.id.str() << " ammo " << ammo << " speed " << type.speed);
            kamikazes.push_back(type.id.str());
        }
        if (type.special_attacks.contains("SUICIDE")) {
            WARN("SUICIDE " << type.id.str() << " cooldown "
                            << type.special_attacks.at("SUICIDE")->cooldown);
            suicides.push_back(type.id.str());
        }
    }
    CHECK(kamikazes.size() == 7);
    CHECK(suicides.size() == 9);

    // The longest distance that lights the fuse, and the countdown it starts.
    for (const auto& id : kamikazes) {
        yard(origin);
        auto range = 0;
        auto duration = 0;
        for (auto d = 55; d >= 1 && range == 0; --d) {
            auto& m = hostile(id, origin + point(d, 0));
            mattack::kamikaze(&m);
            if (m.has_effect(countdown)) {
                range = d;
                duration = to_turns<int>(m.get_effect_dur(countdown));
            }
            g->remove_zombie(m);
        }
        WARN("ignition " << id << " range " << range << " countdown " << duration << " turns");
        const auto expected = std::map<std::string, std::pair<int, int>>{
            {"mon_EMP_hack", {5, 4}},       {"mon_c4_hack", {10, 11}},
            {"mon_flashbang_hack", {9, 6}}, {"mon_gasbomb_hack", {6, 6}},
            {"mon_grenade_hack", {7, 6}},   {"mon_mininuke_hack", {26, 21}},
            {"mon_unstable_grub", {3, 6}}};
        CHECK(range == expected.at(id).first);
        CHECK(duration == expected.at(id).second);
    }

    struct sample {
        std::string stage;
        std::string id;
    };
    const auto cases = std::vector<sample>{
        {.stage = "grenade", .id = "mon_grenade_hack"},
        {.stage = "flashbang", .id = "mon_flashbang_hack"},
        {.stage = "emp", .id = "mon_EMP_hack"},
        {.stage = "c4", .id = "mon_c4_hack"},
        {.stage = "gas", .id = "mon_gasbomb_hack"},
        {.stage = "grub", .id = "mon_unstable_grub"}};
    for (const auto& row : cases) {
        yard(origin);
        const auto roll = rng_scope{2654435761U};
        const auto center = origin + point(2, 0);
        auto& m = hostile(row.id, center);
        for (const auto& [name, offset] :
             {std::pair{"mon_zombie", point(1, 0)}, std::pair{"mon_zombie", point(3, 0)},
              std::pair{"mon_secubot", point(0, 2)}}) {
            auto& w = hostile(name, center + offset);
            w.add_effect(efftype_id("stunned"), 600_turns);
        }
        capture(row.stage + "_before");
        mattack::kamikaze(&m);
        REQUIRE(m.has_effect(countdown));
        const auto lit = to_turns<int>(m.get_effect_dur(countdown));
        auto turns = 0;
        auto saved = false;
        while (!m.is_dead() && turns < 100) {
            calendar::turn += 1_turns;
            ++turns;
            m.process_turn();
            const auto left =
                m.has_effect(countdown) ? to_turns<int>(m.get_effect_dur(countdown)) : -1;
            if (!saved && (turns * 2 >= lit || left == 1)) {
                capture(row.stage + "_lit");
                WARN(
                    row.stage << " saved mid countdown after " << turns << " turns, left " << left);
                saved = true;
            }
            mattack::kamikaze(&m);
        }
        explosion_handler::get_explosion_queue().execute();
        WARN(row.stage << " lit " << lit << " turns, exploded on turn " << turns << " after");
        CHECK(turns == lit - 1);
        g->cleanup_dead();
        wounds(row.stage, center);
        capture(row.stage + "_after");
    }

    // Killed while the fuse burns, a drone leaves no blast.
    for (const auto& row : cases) {
        yard(origin);
        const auto roll = rng_scope{2654435761U};
        const auto center = origin + point(2, 0);
        auto& m = hostile(row.id, center);
        hostile("mon_zombie", center + point(1, 0)).add_effect(efftype_id("stunned"), 600_turns);
        mattack::kamikaze(&m);
        REQUIRE(m.has_effect(countdown));
        m.set_hp(-7);
        m.die(&who);
        explosion_handler::get_explosion_queue().execute();
        g->cleanup_dead();
        wounds("killed " + row.stage, center);
        if (row.stage == "grenade") { capture("grenade_killed"); }
    }

    // SUICIDE kills the monster itself within 2 tiles; its death function does the rest.
    for (const auto& id : suicides) {
        yard(origin);
        const auto roll = rng_scope{2654435761U};
        auto range = 0;
        for (auto d = 5; d >= 1 && range == 0; --d) {
            auto& m = hostile(id, origin + point(d, 0));
            mattack::suicide(&m);
            if (m.is_dead()) { range = d; }
            if (range == 0) { g->remove_zombie(m); }
        }
        explosion_handler::get_explosion_queue().execute();
        g->cleanup_dead();
        WARN("suicide " << id << " range " << range);
        CHECK(range == 2);
        wounds("suicide " + id, origin + point(range, 0));
    }

    // DETONATE drops up to three armed bombs from the ammunition that is left.
    struct pockets {
        std::string stage;
        std::string id;
        std::string ammo;
        int count;
    };
    const auto carriers = std::vector<pockets>{
        {.stage = "det_full", .id = "mon_zombie_grenadier", .ammo = "", .count = 0},
        {.stage = "det_grenade",
         .id = "mon_zombie_grenadier",
         .ammo = "bot_grenade_hack",
         .count = 2},
        {.stage = "det_flash",
         .id = "mon_zombie_grenadier",
         .ammo = "bot_flashbang_hack",
         .count = 1},
        {.stage = "det_gas", .id = "mon_zombie_grenadier", .ammo = "bot_gasbomb_hack", .count = 1},
        {.stage = "det_c4", .id = "mon_zombie_grenadier", .ammo = "bot_c4_hack", .count = 1},
        {.stage = "det_empty", .id = "mon_zombie_grenadier", .ammo = "none", .count = 0},
        {.stage = "det_elite", .id = "mon_zombie_grenadier_elite", .ammo = "", .count = 0}};
    for (const auto& row : carriers) {
        yard(origin);
        const auto roll = rng_scope{2654435761U};
        const auto center = origin + point(8, 0);
        auto& m = hostile(row.id, center);
        if (row.ammo == "none") {
            m.ammo.clear();
        } else if (!row.ammo.empty()) {
            m.ammo.clear();
            m.ammo[itype_id(row.ammo)] = row.count;
        }
        hostile("mon_zombie", center + point(2, 0)).add_effect(efftype_id("stunned"), 600_turns);
        capture(row.stage + "_before");
        m.set_hp(-7);
        m.die(&who);
        explosion_handler::get_explosion_queue().execute();
        g->cleanup_dead();
        WARN(row.stage << " dropped: " << ground(center));
        capture(row.stage + "_dropped");
        auto last = ground(center);
        for (auto turn = 1; turn <= 40; ++turn) {
            calendar::turn += 1_turns;
            here.process_items();
            explosion_handler::get_explosion_queue().execute();
            g->cleanup_dead();
            const auto now = ground(center);
            if (now != last
                && (turn % 5 == 0 || now.find("_act") == std::string::npos
                    || now.size() + 20 < last.size())) {
                WARN(row.stage << " turn " << turn << ": " << now);
            }
            last = now;
            if (turn == 3) { capture(row.stage + "_ticking"); }
        }
        wounds(row.stage, center);
        // The gas bomb from a pocket never counts down.
        if (row.stage == "det_gas") {
            CHECK(ground(center).find("gasbomb_act charges 20") != std::string::npos);
        }
        capture(row.stage + "_after");
    }
}

} // namespace
#endif
