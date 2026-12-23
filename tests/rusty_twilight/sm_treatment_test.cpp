#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "item.h"
#    include "iuse_actor.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"
#    include "units_energy.h"

#    include <array>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto bandaged = efftype_id("bandaged");
const auto bite = efftype_id("bite");
const auto bleed = efftype_id("bleed");
const auto disabled = efftype_id("disabled");
const auto disinfected = efftype_id("disinfected");
const auto arm_l = bodypart_str_id("arm_l");
const auto arm_r = bodypart_str_id("arm_r");
const auto leg_l = bodypart_str_id("leg_l");
const auto leg_r = bodypart_str_id("leg_r");
const auto torso = bodypart_str_id("torso");

/// Remove all effects, dressings and needs, and set a clock 100 turns after noon, so that no
/// periodic change falls on the first turn.
auto rest() -> void {
    auto& who = get_avatar();
    calendar::turn = calendar::turn_zero + 2_days + 12_hours + 100_turns;
    for (auto pass = 0; pass < 2; ++pass) {
        who.clear_effects();
        who.process_effects();
    }
    who.clear_morale();
    who.set_pain(0);
    who.set_painkiller(0);
    who.set_stim(0);
    who.set_thirst(0);
    who.set_fatigue(0);
    who.set_healthy(0);
    who.set_healthy_mod(0);
    who.set_all_parts_hp_to_max();
    for (const auto& bp : who.get_all_body_parts(true)) {
        who.get_part(bp).set_damage_bandaged(0);
        who.get_part(bp).set_damage_disinfected(0);
    }
    who.set_stamina(who.get_stamina_max());
    who.set_moves(0);
}

/// Update the survivor in the order of game::do_turn.
auto pass_turns(const int turns) -> void {
    auto& who = get_avatar();
    for (auto turn = 0; turn < turns; ++turn) {
        calendar::turn += 1_turns;
        who.update_body();
        who.process_turn();
        who.set_moves(0);
    }
}

auto hp(const bodypart_str_id& bp) -> int { return get_avatar().get_part_hp_cur(bp.id()); }

auto state_of(const bodypart_str_id& bp) -> std::string {
    auto& who = get_avatar();
    auto out = bp.str() + " hp " + std::to_string(hp(bp)) + "/"
             + std::to_string(who.get_part_hp_max(bp.id()));
    const auto effect = [&](const efftype_id& id) {
        if (who.has_effect(id, bp)) {
            out += " " + id.str() + " " + std::to_string(to_turns<int>(who.get_effect_dur(id, bp)))
                 + "s i" + std::to_string(who.get_effect_int(id, bp));
        }
    };
    effect(disabled);
    effect(bandaged);
    effect(disinfected);
    effect(bite);
    effect(bleed);
    out += " counters " + std::to_string(who.get_part(bp.id()).get_damage_bandaged()) + "/"
         + std::to_string(who.get_part(bp.id()).get_damage_disinfected());
    return out;
}

auto report(const std::string& stage) -> void {
    for (const auto& bp : {torso, arm_l, arm_r, leg_l, leg_r}) {
        WARN(stage << " " << state_of(bp));
    }
    WARN(stage << " pain " << get_avatar().get_pain());
}

/// Both dressings of level 4 on a damaged part, with counters for all of its damage.
auto dress(const bodypart_str_id& bp, const time_duration& left, const int counter) -> void {
    auto& who = get_avatar();
    who.add_effect(bandaged, left, bp);
    who.add_effect(disinfected, left, bp);
    who.get_effect(bandaged, bp).set_duration(left);
    who.get_effect(disinfected, bp).set_duration(left);
    who.get_part(bp.id()).set_damage_bandaged(counter);
    who.get_part(bp.id()).set_damage_disinfected(counter);
}

/// A splinted arm and a leg without a splint, both broken, and two parts that are only hurt.
auto splints(const native_saves& saves) -> void {
    auto& who = get_avatar();
    rest();
    const auto roll = rng_scope{2654435761U};
    for (const auto& bp : {arm_l, leg_r, arm_r, torso}) { who.set_part_hp_cur(bp.id(), 30); }
    who.add_effect(disabled, 1_turns, arm_l);
    who.add_effect(disabled, 1_turns, leg_r);
    REQUIRE_FALSE(who.wear_item(item::spawn("arm_splint"), false));
    for (const auto& bp : {arm_l, arm_r, leg_r, torso}) {
        dress(bp, 1_days, who.get_part_hp_max(bp.id()) - 30);
    }
    for (const auto* const worn : who.worn) {
        if (worn->typeId() == itype_id("arm_splint")) {
            WARN("arm_splint side " << static_cast<int>(worn->get_side()));
            CHECK(worn->get_side() == side::LEFT);
        }
    }
    report("splint_before");
    saves.capture("splint_before");
    pass_turns(600);
    report("splint_later");
    saves.capture("splint_later");

    // Count the healing of many single regeneration steps from the same state.
    auto splinted = 0;
    auto bare = 0;
    constexpr auto steps = 20'000;
    for (auto n = 0; n < steps; ++n) {
        for (const auto& bp : {arm_l, leg_r}) {
            who.set_part_hp_cur(bp.id(), 30);
            dress(bp, 86'399_seconds, 54);
        }
        who.regen(1);
        splinted += hp(arm_l) - 30;
        bare += hp(leg_r) - 30;
    }
    WARN("regen(1) x " << steps << " from hp 30 with both dressings: arm_l in splint " << splinted
                       << " leg_r broken without splint " << bare << " rest_quality "
                       << who.rest_quality());
    for (const auto& bp : {arm_l, torso}) {
        WARN("healing_rate_medicine at rest 0 "
             << bp.str() << " per turn " << who.healing_rate_medicine(0, bp.id()) << " times 86400 "
             << who.healing_rate_medicine(0, bp.id()) * 86400);
    }
    if (auto* const worn = who.worn.front(); worn != nullptr) {
        WARN("first worn item " << worn->typeId().str());
    }
}

/// Disinfectant on a bite of the torso, with the chance for the bite raised to certain.
auto disinfect(const native_saves& saves) -> void {
    auto& who = get_avatar();
    rest();
    const auto roll = rng_scope{2654435761U};
    who.set_part_hp_cur(torso.id(), 60);
    who.add_effect(bite, 1_turns, torso);
    auto& bottle = who.i_add(item::spawn("disinfectant"), false);
    auto actor = heal_actor();
    actor.disinfectant_power = 4;
    actor.disinfectant_scaling = 1;
    actor.bite = 1.0F;
    const auto charges = bottle.charges;
    report("disinfect_before");
    WARN("disinfect_before charges " << charges);
    saves.capture("disinfect_before");
    const auto used = actor.finish_using(who, who, bottle, torso);
    who.consume_charges(bottle, used);
    report("disinfect_after");
    WARN("disinfect_after charges used " << used << " left " << bottle.charges);
    saves.capture("disinfect_after");
    pass_turns(1);
    WARN("one turn later " << state_of(torso) << " medicine x 86400 "
                           << who.healing_rate_medicine(0, torso.id()) * 86400);
}

/// Both dressings at once pin the two formulas of the medicine on an arm and on the torso.
auto medicine() -> void {
    auto& who = get_avatar();
    rest();
    const auto roll = rng_scope{2654435761U};
    for (const auto& bp : {arm_r, torso}) {
        who.set_part_hp_cur(bp.id(), 40);
        auto actor = heal_actor();
        actor.bandages_power = 4;
        actor.disinfectant_power = 4;
        auto cloth = item::spawn("bandages");
        actor.finish_using(who, who, *cloth, bp);
        WARN("treated " << state_of(bp));
    }
    pass_turns(1);
    for (const auto& bp : {arm_r, torso}) {
        WARN("one turn after " << state_of(bp) << " medicine x 86400 "
                               << who.healing_rate_medicine(0, bp.id()) * 86400);
    }
    CHECK(who.healing_rate_medicine(0, arm_r.id()) * 86400 == Approx(16).margin(0.001));
    CHECK(who.healing_rate_medicine(0, torso.id()) * 86400 == Approx(12).margin(0.001));
}

/// Cauterize a bleeding leg with a soldering iron, by the values of cauterize_actor.
auto cauterize(const native_saves& saves) -> void {
    auto& who = get_avatar();
    rest();
    const auto roll = rng_scope{2654435761U};
    who.add_effect(bleed, 10_minutes, leg_l);
    auto iron = item::spawn("soldering_iron");
    iron->ammo_set(itype_id("battery"), 20);
    who.wield(std::move(iron));
    report("cauterize_before");
    WARN("cauterize_before iron charges "
         << who.primary_weapon().ammo_remaining() << " per use "
         << who.primary_weapon().ammo_required());
    saves.capture("cauterize_before");
    auto actor = heal_actor();
    actor.limb_power = -2;
    actor.head_power = -2;
    actor.torso_power = -2;
    actor.bleed = 1.0F;
    actor.bite = 0.5F;
    actor.finish_using(who, who, who.primary_weapon(), leg_l);
    who.mod_pain(15);
    who.consume_charges(who.primary_weapon(), 1);
    report("cauterize_after");
    WARN("cauterize_after iron charges " << who.primary_weapon().ammo_remaining());
    CHECK_FALSE(who.has_effect(bleed, leg_l));
    saves.capture("cauterize_after");
    who.remove_primary_weapon();
}

/// The integrated toolset of bio_tools holds no charges of its own, so a use takes no power.
auto toolset() -> void {
    auto& who = get_avatar();
    rest();
    who.add_bionic(bionic_id("bio_tools"));
    who.set_max_power_level(units::from_kilojoule(100));
    who.set_power_level(units::from_kilojoule(5));
    auto tool = item::spawn("toolset");
    const auto own = tool->charges;
    const auto gone = who.consume_charges(*tool, 1);
    WARN("toolset consume_charges 1: charges field "
         << own << " -> " << tool->charges << " item used up " << gone << " power J "
         << units::to_joule(who.get_power_level()));
    CHECK(who.get_power_level() == units::from_kilojoule(5));
}

/// The dressing levels of BN's heal_actor at several first aid skills.
auto levels() -> void {
    auto& who = get_avatar();
    for (const auto skill : {0, 1, 3, 10}) {
        who.set_skill_level(skill_id("firstaid"), skill);
        auto actor = heal_actor();
        actor.bandages_power = 4;
        actor.bandages_scaling = 1;
        actor.disinfectant_power = 2;
        actor.disinfectant_scaling = 0.5F;
        WARN("firstaid " << skill << " bandage power 4 scaling 1 level "
                         << actor.get_bandaged_level(who)
                         << " disinfectant power 2 scaling 0.5 level "
                         << actor.get_disinfected_level(who));
    }
    who.set_skill_level(skill_id("firstaid"), 0);
}

/// Splints, disinfectant and cauterizing with BN's own rules, saved before and after.
TEST_CASE_METHOD(native_saves, "rusty_twilight_treatment", "[.][crt_native_treatment]") {
    prepare("CRT Medic");
    set_time(calendar::turn_zero + 2_days + 12_hours);
    use_real_mapgen();
    get_avatar().unset_mutation(trait_id("DEBUG_STORAGE"));
    splints(*this);
    disinfect(*this);
    medicine();
    cauterize(*this);
    levels();
    toolset();
}

} // namespace
#endif
