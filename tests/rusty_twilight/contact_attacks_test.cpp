#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "mattack_common.h"
#    include "math/rng_scope.h"
#    include "mattack_actors.h"
#    include "monster.h"
#    include "mtype.h"
#    include "native_saves.h"
#    include "projectile.h"
#    include "skill.h"
#    include "type_id.h"

#    include <iostream>
#    include <map>
#    include <memory>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

struct contact_row {
    std::string name;
    std::string monster;
    std::string attack;
    bool held = false;
};

struct contact_effect {
    int count = 0;
    int low_s = 1 << 30;
    int high_s = 0;
    std::map<int, int> levels;
};

/// Use one special attack many times on a fresh target and print how often
/// each body part, damage value and effect came out.
auto measure_contact(const contact_row& row, const int uses) -> void {
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    auto* const m = g->place_critter_at(mtype_id(row.monster), origin + point_east);
    REQUIRE(m != nullptr);
    get_map().build_map_cache(0);
    // A thrown survivor also takes damage from the landing, so the throw is off here.
    auto special = std::unique_ptr<mattack_actor>(m->type->special_attacks.at(row.attack)->clone());
    if (auto* const melee = dynamic_cast<melee_actor*>(special.get())) { melee->throw_strength = 0; }
    auto moved = 0;
    auto harmed = 0;
    auto not_used = 0;
    auto parts = std::map<std::string, int>{};
    auto damage = std::map<int, int>{};
    auto effects = std::map<std::string, contact_effect>{};
    auto costs = std::map<int, int>{};
    for (auto n = 0; n < uses; ++n) {
        who.setpos(origin);
        for (auto pass = 0; pass < 2; ++pass) {
            who.clear_effects();
            who.process_effects();
        }
        who.set_all_parts_hp_to_max();
        who.set_pain(0);
        who.set_stamina(who.get_stamina_max());
        who.dodges_left = 1;
        who.set_skill_level(skill_id("dodge"), 0);
        m->clear_effects();
        m->setpos(origin + point_east);
        if (row.held) {
            who.add_effect(efftype_id("grabbed"), 1_minutes, bodypart_str_id("torso"));
        }
        m->set_moves(1000);
        m->anger = 100;
        m->set_dest(who.bub_pos());
        if (!special->call(*m)) { ++not_used; }
        ++costs[1000 - m->get_moves()];
        auto lost = 0;
        for (const auto& bp : who.get_all_body_parts(true)) {
            const auto here_lost = who.get_hp_max(bp) - who.get_hp(bp);
            if (here_lost > 0) {
                ++parts[bp.id().str()];
                lost += here_lost;
            }
        }
        if (lost > 0) {
            ++harmed;
            ++damage[lost];
        }
        if (who.bub_pos() != origin) { ++moved; }
        for (const auto& [id, by_part] : who.get_effects()) {
            for (const auto& [bp, e] : by_part) {
                if (e.is_removed() || (row.held && id.str() == "grabbed")) { continue; }
                auto& seen = effects[id.str() + "@" + bp.str()];
                ++seen.count;
                seen.low_s = std::min(seen.low_s, to_turns<int>(e.get_duration()));
                seen.high_s = std::max(seen.high_s, to_turns<int>(e.get_duration()));
                ++seen.levels[e.get_intensity()];
            }
        }
    }
    std::cout << "MEASURE contact " << row.name << " " << row.monster << " " << row.attack
              << " uses " << uses << " not_used " << not_used << " harmed " << harmed
              << " dodge " << who.get_dodge() << " flung " << moved << " move_cost";
    for (const auto& [value, count] : costs) { std::cout << " " << value << ":" << count; }
    std::cout << std::endl << "MEASURE contact " << row.name << " parts";
    for (const auto& [value, count] : parts) { std::cout << " " << value << ":" << count; }
    std::cout << std::endl << "MEASURE contact " << row.name << " damage";
    for (const auto& [value, count] : damage) { std::cout << " " << value << ":" << count; }
    std::cout << std::endl;
    for (const auto& [id, seen] : effects) {
        std::cout << "MEASURE contact " << row.name << " effect " << id << " count " << seen.count
                  << " s " << seen.low_s << ".." << seen.high_s << " levels";
        for (const auto& [value, count] : seen.levels) {
            std::cout << " " << value << ":" << count;
        }
        std::cout << std::endl;
    }
    g->remove_zombie(*m);
    who.setpos(origin);
}

auto strip_survivor() -> void {
    auto& who = get_avatar();
    while (who.takeoff(who.i_at(-2))) {}
    who.inv_clear();
}

/// Use bites, scratches, smashes and stings thousands of times on a survivor
/// without skills, to get the parts, damage and effects of each. Then save a
/// poisoned survivor after snake and triffid blows, and a signal maw before and
/// after its first uncanny dodge of a shot.
TEST_CASE_METHOD(native_saves, "rusty_twilight_contact_attacks", "[.][crt_native_contact_attacks]") {
    prepare("CRT Fang", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    for (const auto& p : here.points_in_radius(origin, 12)) {
        here.i_clear(p);
        here.ter_set(p, ter_id("t_floor"));
        here.furn_set(p, furn_id("f_null"));
    }
    strip_survivor();
    for (const auto& bp : who.get_all_body_parts(true)) { REQUIRE(who.get_armor_cut(bp) == 0); }
    std::cout << "MEASURE contact survivor dex " << who.get_dex() << " dodge " << who.get_dodge()
              << std::endl;
    const auto roll = rng_scope{2654435761U};
    const auto rows = std::vector<contact_row>{
        {.name = "a", .monster = "mon_zombie", .attack = "bite"},
        {.name = "b", .monster = "mon_zombie", .attack = "bite", .held = true},
        {.name = "c", .monster = "mon_centipede_small", .attack = "bite"},
        {.name = "e", .monster = "mon_zombie", .attack = "scratch"},
        {.name = "f", .monster = "mon_zombie_hulk", .attack = "smash"},
        {.name = "g", .monster = "mon_gator", .attack = "bite"},
        {.name = "h_sting", .monster = "mon_bee", .attack = "sting"},
        {.name = "h_surgeon", .monster = "mon_zombie_surgeon", .attack = "scratch"},
        {.name = "h_inject", .monster = "mon_zombie_surgeon", .attack = "inject"}};
    for (const auto& row : rows) {
        const auto probe = mtype_id(row.monster);
        std::cout << "MEASURE contact " << row.name << " has_attacks";
        for (const auto& [id, unused] : probe->special_attacks) { std::cout << " " << id; }
        std::cout << std::endl;
        if (!probe->special_attacks.contains(row.attack)) { continue; }
        measure_contact(row, 20000);
    }

    for (auto pass = 0; pass < 2; ++pass) {
        who.clear_effects();
        who.process_effects();
    }
    who.set_all_parts_hp_to_max();
    for (const auto* const id : {"mon_rattlesnake", "mon_triffid"}) {
        auto* const m = g->place_critter_at(mtype_id(id), origin + point_east);
        REQUIRE(m != nullptr);
        m->no_extra_death_drops = true;
        const auto wanted = efftype_id(std::string(id) == "mon_rattlesnake" ? "badpoison"
                                                                              : "paralyzepoison");
        auto blows = 0;
        while (!who.has_effect(wanted) && blows < 200) {
            who.set_all_parts_hp_to_max();
            m->set_moves(100);
            m->melee_attack(who);
            ++blows;
        }
        CHECK(who.has_effect(wanted));
        std::cout << "MEASURE contact venom " << id << " blows " << blows << " has "
                  << who.has_effect(wanted) << std::endl;
        g->remove_zombie(*m);
    }
    who.set_moves(0);
    std::cout << "MEASURE contact venom_start effects";
    for (const auto& [id, by_part] : who.get_effects()) {
        for (const auto& [bp, e] : by_part) {
            if (e.is_removed()) { continue; }
            std::cout << " " << id.str() << "@" << bp.str() << "("
                      << to_turns<int>(e.get_duration()) << "s," << e.get_intensity() << ")";
        }
    }
    std::cout << std::endl;
    capture("venom_start");

    for (auto pass = 0; pass < 2; ++pass) {
        who.clear_effects();
        who.process_effects();
    }
    who.set_all_parts_hp_to_max();
    auto* const maw = g->place_critter_at(mtype_id("mon_signal_maw"), origin + point(3, 0));
    REQUIRE(maw != nullptr);
    maw->no_extra_death_drops = true;
    maw->set_moves(0);
    here.build_map_cache(0);
    std::cout << "MEASURE contact maw dodge " << maw->get_dodge() << " cost "
              << maw->get_uncanny_dodge_cost() << " hp " << maw->get_hp() << std::endl;
    capture("maw_before");
    auto shot = projectile{};
    shot.impact = damage_instance::physical(0, 1, 0);
    shot.speed = 1000;
    auto dodged = false;
    auto shots = 0;
    while (!dodged && shots < 200) {
        const auto moves = maw->get_moves();
        const auto health = maw->get_hp();
        auto attack = dealt_projectile_attack{
            .proj = shot,
            .hit_critter = nullptr,
            .dealt_dam = {},
            .end_point = maw->bub_pos(),
            .missed_by = 0.0,
            .trajectory = {}};
        static_cast<Creature*>(maw)->deal_projectile_attack(&who, nullptr, attack);
        ++shots;
        dodged = maw->get_moves() == moves - maw->get_uncanny_dodge_cost();
        std::cout << "MEASURE contact maw shot " << shots << " dodged " << dodged << " hp_lost "
                  << health - maw->get_hp() << " moves " << maw->get_moves() << std::endl;
    }
    CHECK(dodged);
    capture("maw_after");
}

} // namespace
#endif
