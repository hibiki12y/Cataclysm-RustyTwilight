#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "game/damage.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "melee.h"
#    include "monattack.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "skill.h"
#    include "type_id.h"

#    include <algorithm>
#    include <array>
#    include <map>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto trained =
    std::array<std::string, 6>{"melee", "bashing", "cutting", "stabbing", "unarmed", "dodge"};

/// Take the whole skill entries away, not only their levels: BN keeps the highest level that a
/// skill had and doubles practice below it. A test of a cap then sets the level again.
auto rest(const int level = 0) -> void {
    auto& who = get_avatar();
    who.clear_effects();
    who.healall(1000);
    who.set_pain(0);
    for (const auto& id : trained) {
        who.get_skill_level_object(skill_id(id)) = SkillLevel();
        if (level > 0) { who.set_skill_level(skill_id(id), level); }
    }
    who.int_max = 8;
    who.reset();
    who.focus_pool = 100;
    who.set_stamina(who.get_stamina_max());
    who.set_moves(1000);
}

auto exercise_of(const std::string& id) -> int {
    return get_avatar().get_skill_level_object(skill_id(id)).exercise(true);
}

auto report() -> std::string {
    auto out = std::string();
    for (const auto& id : trained) { out += " " + id + "=" + std::to_string(exercise_of(id)); }
    return out;
}

auto wield(const std::string& id) -> void {
    auto& who = get_avatar();
    if (who.is_armed()) { who.remove_primary_weapon(); }
    if (!id.empty()) { who.wield(item::spawn(id)); }
    REQUIRE(who.is_armed() == !id.empty());
}

/// The smallest and largest exercise of each skill over many single events, and how often it
/// rose at all.
struct spread {
    struct range {
        int least = 1'000'000;
        int most = 0;
        int rose = 0;
    };
    std::map<std::string, range> skills;
    int events = 0;

    auto add() -> void {
        ++events;
        for (const auto& id : trained) {
            auto& r = skills[id];
            const auto value = exercise_of(id);
            r.least = std::min(r.least, value);
            r.most = std::max(r.most, value);
            r.rose += value > 0 ? 1 : 0;
        }
    }

    auto text() const -> std::string {
        auto out = " events " + std::to_string(events) + " :";
        for (const auto& id : trained) {
            const auto found = skills.find(id);
            if (found == skills.end() || found->second.rose == 0) { continue; }
            const auto& r = found->second;
            out += " " + id + " " + std::to_string(r.least) + ".." + std::to_string(r.most) + " in "
                 + std::to_string(r.rose);
        }
        return out;
    }
};

auto place(const std::string& type, const tripoint_bub_ms& p) -> monster& {
    if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
    auto* const m = g->place_critter_at(mtype_id(type), p);
    REQUIRE(m != nullptr);
    return *m;
}

struct blow {
    std::string stage;
    std::string weapon;
    bool hit = true;
    std::string target = "mon_zombie";
    int distance = 1;
    int level = 0;
    int target_hp = 0;
};

struct outcome {
    bool hit = false;
    bool crit = false;
    bool killed = false;
    int damage = 0;
};

/// One blow of the survivor without a technique, or a reach attack at two squares.
auto strike(const blow& b, monster& target) -> outcome {
    auto& who = get_avatar();
    rest(b.level);
    // A weapon wears out after many blows and then breaks, so each blow gets a new one.
    wield(b.weapon);
    target.clear_effects();
    target.set_hp(b.target_hp > 0 ? b.target_hp : target.get_hp_max());
    target.set_moves(0);
    const auto before = target.get_hp();
    melee::clear_stats();
    if (b.distance > 1) {
        who.reach_attack(target.bub_pos());
    } else {
        who.melee_attack(target, false);
    }
    const auto stats = melee::get_stats();
    REQUIRE(stats.attack_count == 1);
    return {.hit = stats.hit_count == 1,
            .crit = stats.actual_crit_count > 0,
            .killed = target.is_dead(),
            .damage = before - target.get_hp()};
}

constexpr auto blows = 3'000;

/// Sample many blows of one weapon, then make one blow of the wanted kind from a clean state and
/// save it, so CRT can read the exercise of that blow.
auto weapon_stage(const native_saves& saves, const blow& b) -> void {
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto p = origin + point(b.distance, 0);
    auto plain = spread();
    auto crits = spread();
    auto kills = spread();
    auto other = spread();
    auto damaged = 0;
    const auto roll = rng_scope{2654435761U};
    for (auto n = 0; n < blows; ++n) {
        auto& target = place(b.target, p);
        const auto result = strike(b, target);
        if (result.hit != b.hit) {
            other.add();
        } else {
            (result.killed ? kills : result.crit ? crits : plain).add();
            damaged += result.damage > 0 ? 1 : 0;
        }
        g->cleanup_dead();
    }
    const auto head =
        b.stage + " weapon " + (b.weapon.empty() ? "fists" : b.weapon) + " target " + b.target
        + " level " + std::to_string(b.level);
    WARN(head << (b.hit ? " hit" : " miss") << plain.text() << " damaging " << damaged);
    if (crits.events > 0) { WARN(head << " critical" << crits.text()); }
    if (kills.events > 0) { WARN(head << " killing" << kills.text()); }
    WARN(head << " the other result" << other.text());
    for (auto n = 0;; ++n) {
        REQUIRE(n < 10'000);
        auto& target = place(b.target, p);
        const auto result = strike(b, target);
        if (result.hit == b.hit && result.killed == (b.target_hp > 0)) {
            WARN(head << " saved:" << report() << " damage " << result.damage);
            break;
        }
        g->cleanup_dead();
    }
    g->cleanup_dead();
    // A killed monster drops loot, and CRT refuses to import some of it.
    get_map().i_clear(p);
    saves.capture(b.stage);
    if (auto* const left = g->critter_at<monster>(p)) { g->remove_zombie(*left); }
}

/// Repeat one event from a clean state, then save the state after one more.
template <typename Event>
auto defence_stage(
    const native_saves& saves, const std::string& stage, const std::string& type,
    const Event& event, const bool save, const std::string& holds = {}) -> void {
    auto& who = get_avatar();
    const auto p = who.bub_pos() + point_east;
    const auto roll = rng_scope{2654435761U};
    auto seen = spread();
    // Events after which the survivor has the effect that `holds` names, counted apart.
    auto held = spread();
    auto nothing = 0;
    const auto caught = [&] { return !holds.empty() && who.has_effect(efftype_id(holds)); };
    for (auto n = 0; n < blows; ++n) {
        rest();
        auto& attacker = place(type, p);
        get_map().build_map_cache(0);
        // Monster attacks look for a target only when the monster walks to it.
        attacker.anger = 100;
        attacker.set_dest(who.bub_pos());
        attacker.set_moves(1000);
        event(attacker);
        if (caught()) {
            held.add();
        } else if (exercise_of("dodge") > 0) {
            seen.add();
        } else {
            ++nothing;
        }
    }
    WARN(stage << " by " << type << seen.text() << " without practice " << nothing);
    if (held.events > 0) { WARN(stage << " by " << type << " with " << holds << held.text()); }
    for (auto n = 0;; ++n) {
        REQUIRE(n < 10'000);
        rest();
        auto& attacker = place(type, p);
        get_map().build_map_cache(0);
        // Monster attacks look for a target only when the monster walks to it.
        attacker.anger = 100;
        attacker.set_dest(who.bub_pos());
        attacker.set_moves(1000);
        event(attacker);
        if (!caught() && exercise_of("dodge") > 0) { break; }
    }
    WARN(stage << " saved:" << report());
    if (save) { saves.capture(stage); }
    who.clear_effects();
    g->remove_zombie(*g->critter_at<monster>(p));
}

/// Make single blows with several weapons, hits and misses, and single attacks against the
/// survivor. Record which skills gain how much exercise, the level cap, and save each result.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_combat_weapon_practice",
    "[.][crt_native_combat_weapon_practice]") {
    prepare("CRT Practice", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto stages = std::array{
        blow{.stage = "bat_hit", .weapon = "bat"},
        blow{.stage = "bat_miss", .weapon = "bat", .hit = false},
        blow{.stage = "knife_hit", .weapon = "knife_combat"},
        blow{.stage = "knife_miss", .weapon = "knife_combat", .hit = false},
        blow{.stage = "fists_hit", .weapon = ""},
        blow{.stage = "fists_miss", .weapon = "", .hit = false},
        blow{.stage = "knuckles_hit", .weapon = "knuckle_steel"},
        blow{.stage = "knuckles_miss", .weapon = "knuckle_steel", .hit = false},
        blow{.stage = "zweihander_reach", .weapon = "zweihander", .distance = 2},
        blow{.stage = "armored_hit", .weapon = "", .target = "mon_tankbot"},
        blow{.stage = "cap_five", .weapon = "bat", .hit = false, .level = 5},
        blow{.stage = "cap_six", .weapon = "bat", .hit = false, .level = 6}};
    for (const auto& b : stages) {
        CAPTURE(b.stage);
        // At level 6 the miss teaches nothing; the stage saves that too.
        weapon_stage(*this, b);
    }
    // A blow that kills trains like any other hit.
    weapon_stage(*this, {.stage = "kill", .weapon = "bat", .target_hp = 1});

    wield("");
    defence_stage(
        *this, "dodged", "mon_zombie", [&](monster& z) { who.deal_melee_attack(&z, -1000); }, true);
    defence_stage(
        *this, "struck", "mon_zombie",
        [&](monster& z) {
            auto dealt = dealt_damage_instance();
            who.deal_melee_hit(&z, 1000, false, damage_instance(DT_BASH, 1.0F), dealt);
        },
        true);
    // A grab that the survivor avoids, and a spray of bile, whatever its result.
    defence_stage(
        *this, "grab_dodged", "mon_zombie_grabber", [&](monster& z) { mattack::grab(&z); }, true,
        "grabbed");
    defence_stage(*this, "boomed", "mon_boomer", [&](monster& z) { mattack::boomer(&z); }, true);

    // The PRED mutations change the amount of a combat skill inside Character::practice.
    for (const auto& trait : {"PRED2", "PRED3", "PRED4"}) {
        who.set_mutation(trait_id(trait));
        auto seen = spread();
        const auto roll = rng_scope{2654435761U};
        for (auto n = 0; n < blows; ++n) {
            rest();
            who.practice(skill_id("bashing"), 4, 10);
            who.focus_pool = 100;
            who.practice(skill_id("dodge"), 4, 10);
            seen.add();
        }
        WARN("practice 4 with " << trait << seen.text());
        who.unset_mutation(trait_id(trait));
    }
    wield("bat");
}

} // namespace
#endif
