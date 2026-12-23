#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "game/damage.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "skill.h"
#    include "type_id.h"

#    include <map>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

constexpr auto samples = 4000;
const auto unarmed = skill_id("unarmed");
const auto athletics = skill_id("swimming");

/// The survivor with strength and dexterity 8, no skill, no mutation and nothing worn.
auto bare() -> avatar& {
    auto& who = get_avatar();
    for (const auto& id : who.get_mutations()) { who.unset_mutation(id); }
    who.worn.clear();
    who.clear_effects();
    who.set_pain(0);
    who.set_painkiller(0);
    who.str_max = 8;
    who.dex_max = 8;
    who.set_skill_level(unarmed, 0);
    who.set_skill_level(athletics, 0);
    who.reset();
    who.set_all_parts_hp_to_max();
    REQUIRE(who.get_str() == 8);
    REQUIRE(who.get_dex() == 8);
    return who;
}

auto mutate(const std::vector<std::string>& ids) -> avatar& {
    auto& who = bare();
    for (const auto& id : ids) { who.set_mutation(trait_id(id)); }
    who.reset();
    who.set_all_parts_hp_to_max();
    return who;
}

auto wear(const std::string& id) -> void {
    REQUIRE_FALSE(get_avatar().wear_item(item::spawn(id), false));
}

auto names(const std::vector<std::string>& ids) -> std::string {
    auto text = std::string{};
    for (const auto& id : ids) { text += id + " "; }
    return text;
}

auto rows(const std::map<int, int>& counts) -> std::string {
    auto text = std::string{};
    for (const auto& [value, n] : counts) {
        text += std::to_string(value) + "x" + std::to_string(n) + " ";
    }
    return text;
}

auto absorb(const bodypart_id& bp, const damage_type type, const float amount, const float mult)
    -> float {
    auto unit = damage_unit(type, amount, 0.0f, mult);
    get_avatar().passive_absorb_hit(bp, unit);
    return unit.amount;
}

/// Shares of turns with a natural attack, and the raw damage of those attacks.
auto attacks(const std::vector<std::string>& ids, const int level, monster& target) -> void {
    auto& who = mutate(ids);
    who.set_skill_level(unarmed, level);
    auto used = 0;
    auto count = std::map<int, int>{};
    auto damage = std::map<int, int>{};
    auto sum = 0.0;
    auto text = std::string{};
    for (auto i = 0; i < samples; ++i) {
        const auto list = who.mutation_attacks(target);
        used += !list.empty();
        count[list.size()]++;
        for (const auto& attack : list) {
            auto total = 0.0f;
            for (const auto& du : attack.damage.damage_units) {
                total += du.amount * du.damage_multiplier;
            }
            damage[static_cast<int>(total * 100)]++;
            sum += total;
            if (text.find(attack.text) == std::string::npos) { text += attack.text + " | "; }
        }
    }
    auto hits = 0;
    for (const auto& [n, times] : damage) { hits += times; }
    WARN(names(ids) << "unarmed " << level << ": turns with attack " << used << "/" << samples
                    << ", attacks per turn " << rows(count) << ", damage*100 " << rows(damage)
                    << ", mean " << (hits ? sum / hits : 0.0) << ", texts " << text);
}

/// Health lost by one monster from the natural attacks of one blow.
auto strikes(const std::vector<std::string>& ids, const int level, monster& target) -> void {
    auto& who = mutate(ids);
    who.set_skill_level(unarmed, level);
    auto lost = std::map<int, int>{};
    for (auto i = 0; i < samples; ++i) {
        target.set_hp(target.get_hp_max());
        auto dealt = dealt_damage_instance{};
        who.perform_special_attacks(target, dealt);
        lost[target.get_hp_max() - target.get_hp()]++;
        who.set_skill_level(unarmed, level);
    }
    target.set_hp(target.get_hp_max());
    WARN(names(ids) << "unarmed " << level << " against " << target.type->id.str()
                    << " health lost " << rows(lost));
}

auto burden(
    const std::vector<std::string>& ids, const std::vector<std::string>& clothes, const int level)
    -> void {
    auto& who = mutate(ids);
    for (const auto& id : clothes) { wear(id); }
    who.set_skill_level(athletics, level);
    who.reset();
    auto text = std::string{};
    for (const auto* part :
         {"torso", "head", "eyes", "mouth", "arm_l", "arm_r", "hand_l", "hand_r", "leg_l", "leg_r",
          "foot_l", "foot_r"}) {
        text += std::string(part) + " " + std::to_string(who.encumb(bodypart_str_id(part))) + ", ";
    }
    WARN("burden " << names(ids) << "worn " << names(clothes) << "athletics " << level << ": "
                   << text << "dodge " << who.get_dodge() << " base " << who.get_dodge_base());
}

/// Measure the natural armor, natural attacks and burden of mutations with the real BN code.
/// Random results are counted over many samples. One save keeps a mutated survivor for import.
TEST_CASE_METHOD(native_saves, "rusty_twilight_natural_body", "[.][crt_native_natural_body]") {
    prepare("CRT Scales", point(6, 6));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& here = get_map();
    const auto origin = get_avatar().bub_pos();
    for (auto y = -5; y <= 5; ++y) {
        for (auto x = -5; x <= 5; ++x) {
            here.ter_set(origin + point(x, y), ter_id("t_floor"));
            here.furn_set(origin + point(x, y), furn_id("f_null"));
            here.i_clear(origin + point(x, y));
        }
    }
    for (auto y = -5; y <= 5; ++y) { here.ter_set(origin + point(-2, y), ter_id("t_wall")); }
    here.build_map_cache(origin.z());

    const auto types = std::map<
        std::string,
        damage_type>{{"bash", DT_BASH}, {"cut", DT_CUT}, {"stab", DT_STAB}, {"bullet", DT_BULLET}};
    for (const auto& ids : std::vector<std::vector<std::string>>{
             {"SCALES"}, {"THICK_SCALES", "THINSKIN"}, {"THINSKIN"}, {"SHELL2"}, {"BARK"}}) {
        mutate(ids);
        for (const auto* part : {"torso", "arm_l"}) {
            auto text = std::string{};
            for (const auto& [name, type] : types) {
                for (const auto amount : {7.0f, 12.0f, 20.0f}) {
                    text += name + " " + std::to_string(static_cast<int>(amount)) + " -> "
                          + std::to_string(absorb(bodypart_id(part), type, amount, 1.0f)) + ", ";
                }
            }
            WARN("armor " << names(ids) << part << ": " << text);
        }
    }
    mutate({"SHELL2"}).activate_mutation(trait_id("SHELL2"));
    WARN("SHELL2 active torso stab 20 -> "
         << absorb(bodypart_id("torso"), DT_STAB, 20, 1.0f) << ", arm "
         << absorb(bodypart_id("arm_l"), DT_STAB, 20, 1.0f));
    // A worn item and a mutation on one whole hit of 20 cut at half effect of the armor.
    for (const auto jacket : {false, true}) {
        for (const auto scales : {false, true}) {
            auto lost = std::map<int, int>{};
            for (auto i = 0; i < 200; ++i) {
                auto& who = scales ? mutate({"SCALES"}) : bare();
                if (jacket) { wear("jacket_leather"); }
                const auto before = who.get_part_hp_cur(bodypart_id("torso"));
                who.deal_damage(
                    nullptr, bodypart_id("torso"), damage_instance(DT_CUT, 20.0f, 0.0f, 0.5f));
                lost[before - who.get_part_hp_cur(bodypart_id("torso"))]++;
            }
            WARN("torso cut 20 res_mult 0.5, jacket "
                 << jacket << " SCALES " << scales << ": health lost " << rows(lost));
        }
    }
    for (const auto& ids : std::vector<std::vector<std::string>>{
             {}, {"LIGHT_BONES"}, {"HOLLOW_BONES"}, {"LIGHT_BONES", "HOLLOW_BONES"}}) {
        for (const auto amount : {10.0f, 7.0f}) {
            auto& who = mutate(ids);
            const auto before = who.get_part_hp_cur(bodypart_id("torso"));
            who.deal_damage(nullptr, bodypart_id("torso"), damage_instance(DT_BASH, amount));
            WARN("bones " << names(ids) << "bash " << amount << " torso lost "
                          << before - who.get_part_hp_cur(bodypart_id("torso")));
        }
    }

    const auto place = [&](const std::string& id, const point& offset) -> monster& {
        auto* const m = g->place_critter_at(mtype_id(id), origin + offset);
        REQUIRE(m != nullptr);
        m->set_moves(0);
        return *m;
    };
    {
        auto& zombie = place("mon_zombie", point_east);
        for (const auto& ids : std::vector<std::vector<std::string>>{
                 {"HORNS_CURLED"},
                 {"FANGS"},
                 {"TAIL_STING"},
                 {"ARM_TENTACLES_4"},
                 {"VINES2"},
                 {"BEAK_PECK"}}) {
            attacks(ids, 0, zombie);
        }
        attacks({"HORNS_CURLED"}, 4, zombie);
        attacks({"BEAK_PECK"}, 4, zombie);
        g->remove_zombie(zombie);
    }
    for (const auto* id : {"mon_zombie_brute", "mon_zombie"}) {
        auto& target = place(id, point_east);
        auto& hidden = place(id, point(-3, 0));
        strikes({"HORNS_CURLED"}, 0, target);
        strikes({"FANGS"}, 0, target);
        strikes({"TAIL_STING"}, 0, target);
        strikes({"ARM_TENTACLES_4"}, 0, target);
        strikes({"VINES2"}, 0, target);
        strikes({"BEAK_PECK"}, 0, target);
        CHECK(hidden.get_hp() == hidden.get_hp_max());
        g->remove_zombie(target);
        g->remove_zombie(hidden);
    }

    for (const auto level : {0, 5}) {
        burden({}, {}, level);
        burden({"CHITIN3"}, {}, level);
        burden({"ARM_TENTACLES"}, {}, level);
        burden({"LARGE"}, {}, level);
        burden({"WEBBED"}, {}, level);
        burden({"WEBBED"}, {"gloves_leather"}, level);
        burden({"CHITIN3"}, {"jacket_leather"}, level);
        burden({}, {"jacket_leather"}, level);
    }

    mutate({"SCALES", "HORNS_CURLED"});
    auto& zombie = place("mon_zombie", point_east);
    WARN("saved: torso cut 20 -> "
         << absorb(bodypart_id("torso"), DT_CUT, 20, 1.0f) << " zombie hp " << zombie.get_hp()
         << " dex " << get_avatar().get_dex());
    capture("natural_body");
}

} // namespace
#endif
