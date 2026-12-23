#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "ballistics.h"
#    include "calendar.h"
#    include "dispersion.h"
#    include "effect.h"
#    include "game.h"
#    include "game/damage.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "mtype.h"
#    include "native_saves.h"
#    include "projectile.h"
#    include "ranged.h"
#    include "skill.h"
#    include "type_id.h"

#    include <algorithm>
#    include <array>
#    include <map>
#    include <optional>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Who shoots: the values that BN reads for the grade of a hit.
struct marksman {
    int dex = 8;
    int per = 8;
    int pistol = 0;
    int throwing = 0;
    bool tired = false;
};

/// Put the shooter back to the start, so that no trial changes the next one.
auto restore(const marksman& m) -> void {
    auto& who = get_avatar();
    who.str_max = 8;
    who.dex_max = m.dex;
    who.per_max = m.per;
    who.int_max = 8;
    who.clear_effects();
    who.reset();
    who.get_skill_level_object(skill_id("pistol")) = SkillLevel();
    who.get_skill_level_object(skill_id("throw")) = SkillLevel();
    who.set_skill_level(skill_id("pistol"), m.pistol);
    who.set_skill_level(skill_id("throw"), m.throwing);
    who.set_stamina(who.get_stamina_max() - (m.tired ? 1 : 0));
    who.recoil = 0;
    who.set_moves(1000);
}

auto revive(monster& m) -> void {
    m.clear_effects();
    m.set_hp(m.get_hp_max());
    m.set_moves(0);
}

/// The grade that BN's severity curve gives to the accuracy that is left after the dodge.
auto grade_of(const double goodhit) -> std::string {
    if (goodhit > 0.8) { return "graze"; }
    if (goodhit > 0.5) { return "normal"; }
    if (goodhit > 0.2) { return "good"; }
    return "critical";
}

struct tally {
    std::map<std::string, int> grades;
    std::map<std::string, int> parts;
    std::map<std::string, int> both;
    int hits = 0;
    int least = 1'000'000;
    int most = 0;

    auto add(const std::string& grade, const std::string& part, const int damage) -> void {
        ++grades[grade];
        ++hits;
        ++parts[part];
        ++both[grade + ":" + part];
        least = std::min(least, damage);
        most = std::max(most, damage);
    }

    auto text() const -> std::string {
        auto out = std::string();
        for (const auto& [k, v] : grades) { out += " " + k + "=" + std::to_string(v); }
        out += " |";
        for (const auto& [k, v] : parts) { out += " " + k + "=" + std::to_string(v); }
        out += " |";
        for (const auto& [k, v] : both) { out += " " + k + "=" + std::to_string(v); }
        if (hits > 0) { out += " | damage " + std::to_string(least) + ".." + std::to_string(most); }
        return out;
    }
};

auto bullet(const std::vector<std::string>& effects) -> projectile {
    auto proj = projectile();
    proj.impact = damage_instance(DT_BULLET, 1000.0F, 1000.0F);
    proj.speed = 1000;
    proj.range = 60;
    for (const auto& e : effects) { proj.add_effect(ammo_effect_str_id(e)); }
    return proj;
}

struct direct_case {
    std::string label;
    std::string target = "debug_mon";
    marksman shooter;
    std::vector<std::string> effects;
    std::vector<double> missed;
    int hp = 0;
};

constexpr auto direct_trials = 20'000;
constexpr auto flight_trials = 5'000;

/// One hit at a time: a new attack with a fixed missed_by for every trial.
auto direct(const direct_case& c, const tripoint_bub_ms& p) -> void {
    auto& who = get_avatar();
    auto* const target = g->place_critter_at(mtype_id(c.target), p);
    REQUIRE(target != nullptr);
    auto gun = item::spawn("glock_19");
    for (const auto missed : c.missed) {
        auto seen = tally();
        const auto roll = rng_scope{2654435761U};
        for (auto n = 0; n < direct_trials; ++n) {
            restore(c.shooter);
            revive(*target);
            if (c.hp > 0) { target->set_hp(c.hp); }
            auto attack = dealt_projectile_attack{
                .proj = bullet(c.effects),
                .hit_critter = nullptr,
                .dealt_dam = dealt_damage_instance(),
                .end_point = p,
                .missed_by = missed};
            target->deal_projectile_attack(&who, &*gun, attack);
            const auto part = attack.dealt_dam.bp_hit;
            if (missed >= 1.0) {
                ++seen.grades["miss"];
            } else if (attack.missed_by >= 1.0) {
                ++seen.grades["dodge"];
            } else {
                seen.add(grade_of(attack.missed_by), part ? part.str() : "none",
                         attack.dealt_dam.total_damage());
            }
        }
        WARN("A " << c.label << " target " << c.target << " hp " << target->get_hp_max() << " dex "
                  << c.shooter.dex << " per " << c.shooter.per << " pistol " << c.shooter.pistol
                  << " tired " << c.shooter.tired << " missed_by " << missed << " n "
                  << direct_trials << " :" << seen.text());
    }
    g->remove_zombie(*target);
}

/// Flat empty ground east of the shooter, long enough for a target at 12 squares.
auto clear_range(const tripoint_bub_ms& origin) -> void {
    auto& here = get_map();
    for (auto y = -6; y <= 6; ++y) {
        for (auto x = -3; x <= 20; ++x) {
            const auto p = origin + point(x, y);
            if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
            here.ter_set(p, ter_id("t_floor"));
            here.furn_set(p, furn_id("f_null"));
            here.i_clear(p);
        }
    }
    clear_fields(0);
    here.build_map_cache(0);
}

struct scene {
    std::string label;
    int distance = 1;
    bool zombie_before = false;
    bool friend_beside = false;
};

/// Shoot or throw whole flights at a debug monster and record who was hit and how.
auto flights(const scene& s, const std::optional<int> dispersion) -> void {
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    clear_range(origin);
    auto creatures = std::vector<std::pair<std::string, monster*>>();
    const auto put =
        [&](const std::string& name, const std::string& type, const tripoint_bub_ms& p) {
            auto* const m = g->place_critter_at(mtype_id(type), p);
            REQUIRE(m != nullptr);
            creatures.emplace_back(name, m);
            return m;
        };
    put("target", "debug_mon", origin + point(s.distance, 0));
    if (s.zombie_before) { put("zombie", "mon_zombie", origin + point(1, 0)); }
    if (s.friend_beside) { put("friend", "mon_zombie", origin + point(1, 0))->friendly = -1; }
    const auto target = origin + point(s.distance, 0);
    auto gun = item::spawn("glock_19");
    auto seen = std::map<std::string, tally>();
    // A projectile can pass through a creature, and BN then names only the last one hit. So
    // count the health that every creature other than the target loses.
    auto passed = std::map<std::string, tally>();
    auto wide = 0;
    auto none = 0;
    const auto shooter = marksman{};
    const auto roll = rng_scope{2654435761U};
    for (auto n = 0; n < flight_trials; ++n) {
        restore(shooter);
        for (auto& [name, m] : creatures) {
            // A creature that died is gone for good, so put a new one in its place.
            if (name != "target" && m->is_dead()) {
                const auto type = m->type->id;
                const auto at = m->bub_pos();
                const auto friendly = m->friendly;
                g->remove_zombie(*m);
                m = g->place_critter_at(type, at);
                REQUIRE(m != nullptr);
                m->friendly = friendly;
            }
            revive(*m);
        }
        for (auto x = 0; x <= 19; ++x) {
            for (auto y = -5; y <= 5; ++y) { get_map().i_clear(origin + point(x, y)); }
        }
        const auto attack =
            dispersion
                ? projectile_attack(
                      bullet({}), origin, target, dispersion_sources(*dispersion), &who, &*gun)
                : ranged::throw_item(who, target, item::spawn("rock"), std::nullopt);
        for (const auto& [name, m] : creatures) {
            const auto lost = m->get_hp_max() - m->get_hp();
            if (name != "target" && lost > 0) { passed[name].add("hurt", "any", lost); }
        }
        const auto found = std::ranges::find_if(creatures, [&](const auto& c) {
            return attack.hit_critter == c.second;
        });
        if (found == creatures.end()) {
            attack.missed_by >= 1.0 ? ++wide : ++none;
            continue;
        }
        const auto part = attack.dealt_dam.bp_hit;
        seen[found->first]
            .add(grade_of(attack.missed_by), part ? part.str() : "none",
                 attack.dealt_dam.total_damage());
    }
    const auto how = dispersion ? "dispersion " + std::to_string(*dispersion) : "throw of a rock";
    for (const auto& [name, t] : seen) {
        WARN("B " << s.label << " distance " << s.distance << " " << how << " n " << flight_trials
                  << " hit " << name << " " << t.hits << " :" << t.text());
    }
    for (const auto& [name, t] : passed) {
        WARN("B " << s.label << " distance " << s.distance << " " << how << " n " << flight_trials
                  << " bystander " << name << " hurt " << t.hits << " health lost " << t.least
                  << ".." << t.most);
    }
    WARN("B " << s.label << " distance " << s.distance << " " << how << " no creature hit: miss "
              << wide << " other " << none);
    clear_range(origin);
}

/// Count which grade and body part BN gives to the survivor's shots and throws: first single
/// hits with a fixed accuracy, then whole flights at fixed distances. Every trial starts from the
/// same shooter and target. CRT compares these shares, not the random streams.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_combat_shot_grading", "[.][crt_native_combat_shot_grading]") {
    prepare("CRT Grades", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto origin = who.bub_pos();
    clear_range(origin);
    const auto quiet = scoped_projectile_animation_suppression{};
    const auto spot = origin + point(3, 0);
    const auto plain = marksman{};
    const auto skilled = marksman{.dex = 12, .per = 12, .pistol = 4};
    const auto cases = std::array{
        direct_case{.label = "curve",
                    .shooter = plain,
                    .missed = {0.0, 0.1, 0.2, 0.35, 0.5, 0.65, 0.8, 0.9, 0.999}},
        direct_case{
            .label = "no_head",
            .target = "mon_blob",
            .shooter = plain,
            .missed = {0.0},
            .hp = 10'000},
        direct_case{.label = "skill", .shooter = skilled, .missed = {0.0, 0.1}},
        direct_case{.label = "tired",
                    .shooter = {.dex = 12, .per = 12, .pistol = 4, .tired = true},
                    .missed = {0.0}},
        direct_case{.label = "no_crit", .shooter = skilled, .effects = {"NO_CRIT"}, .missed = {0.0}},
        direct_case{
            .label = "nogib",
            .target = "mon_zombie",
            .shooter = plain,
            .effects = {"NOGIB"},
            .missed = {0.0, 0.9}},
        direct_case{
            .label = "animal", .target = "mon_rabbit", .shooter = plain, .missed = {0.0, 0.9}},
        direct_case{
            .label = "no_damage", .shooter = plain, .effects = {"NO_DAMAGE"}, .missed = {0.0}}};
    for (const auto& c : cases) { direct(c, spot); }

    const auto scenes = std::array{
        scene{.label = "alone", .distance = 1}, scene{.label = "alone", .distance = 6},
        scene{.label = "alone", .distance = 12},
        scene{.label = "zombie_before", .distance = 6, .zombie_before = true},
        scene{.label = "friend_beside", .distance = 6, .friend_beside = true}};
    for (const auto& s : scenes) {
        flights(s, 172);
        flights(s, 600);
    }
    for (const auto distance : {1, 4, 8}) {
        flights({.label = "alone", .distance = distance}, std::nullopt);
    }

    // The stage keeps the survivor and one target after one hit, for the import.
    clear_range(origin);
    restore(skilled);
    auto* const target = g->place_critter_at(mtype_id("mon_zombie"), spot);
    REQUIRE(target != nullptr);
    {
        const auto roll = rng_scope{2654435761U};
        auto gun = item::spawn("glock_19");
        auto attack = dealt_projectile_attack{
            .proj = bullet({"NOGIB"}),
            .hit_critter = nullptr,
            .dealt_dam = dealt_damage_instance(),
            .end_point = spot,
            .missed_by = 0.999};
        target->deal_projectile_attack(&who, &*gun, attack);
        WARN("after: mon_zombie hp "
             << target->get_hp() << "/" << target->get_hp_max() << " dealt "
             << attack.dealt_dam.total_damage());
    }
    REQUIRE_FALSE(target->is_dead());
    target->set_moves(0);
    capture("after");
}

} // namespace
#endif
