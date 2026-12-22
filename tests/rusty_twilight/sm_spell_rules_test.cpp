#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "effect.h"
#    include "game.h"
#    include "item.h"
#    include "magic/magic.h"
#    include "map/field_type.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "mtype.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <array>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Empty the ground around the caster, and give the caster empty hands and full health.
auto clear_yard(const tripoint_bub_ms& origin) -> void {
    auto& here = get_map();
    auto& who = get_avatar();
    clear_fields(0);
    who.setpos(origin);
    who.remove_primary_weapon();
    who.clear_effects();
    who.set_pain(0);
    who.set_all_parts_hp_to_max();
    for (const auto& p : here.points_in_radius(origin, 15)) {
        if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
        here.i_clear(p);
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
    }
    here.build_map_cache(0);
}

/// Place a creature that drops no random loot and has no moves to spend.
auto place_idle(const std::string& id, const tripoint_bub_ms& p) -> monster& {
    auto* const m = g->place_critter_at(mtype_id(id), p);
    REQUIRE(m != nullptr);
    m->no_extra_death_drops = true;
    m->set_moves(0);
    return *m;
}

/// Run the effects of a level 0 spell without its cost and failure roll.
auto cast(const std::string& id, const tripoint_bub_ms& target) -> void {
    REQUIRE(spell_id(id).is_valid());
    spell(spell_id(id)).cast_all_effects(get_avatar(), target);
}

auto pass_turn(monster& m) -> void {
    calendar::turn += 1_turns;
    m.process_turn();
    m.set_moves(0);
}

/// BN reads min_dot and min_pierce but no rule uses them. Hit a target with each
/// of the three spells that set min_dot, take away the fire that heat can start,
/// and wait 10 turns: no health is lost. The skeleton has 15 armor against a
/// 17-damage spell with 14 pierce, and the armor still counts in full.
auto unused_dot(const native_saves& saves, const tripoint_bub_ms& origin) -> void {
    struct sample {
        std::string stage;
        std::string id;
        std::string target;
        std::string status;
        int least;
        int most;
    };
    const auto cases = std::array{
        sample{.stage = "grasp",
               .id = "druid_veggrasp",
               .target = "mon_zombie",
               .status = "entangled",
               .least = 7,
               .most = 8},
        sample{.stage = "roots",
               .id = "druid_rootstrike",
               .target = "mon_skeleton",
               .status = "root_impale",
               .least = 0,
               .most = 3},
        // The heat can also set the zombie on fire, which costs 5 to 10 more at once.
        sample{.stage = "flame",
               .id = "flamebreath",
               .target = "mon_zombie",
               .status = "",
               .least = 18,
               .most = 32}};
    for (const auto& row : cases) {
        CAPTURE(row.stage);
        REQUIRE(spell_id(row.id)->min_dot > 0);
        clear_yard(origin);
        const auto target = origin + point(3, 0);
        auto& m = place_idle(row.target, target);
        saves.capture(row.stage + "_before");
        cast(row.id, target);
        const auto lost = m.get_hp_max() - m.get_hp();
        CHECK(lost >= row.least);
        CHECK(lost <= row.most);
        m.remove_effect(efftype_id("onfire"));
        if (!row.status.empty()) { CHECK(m.get_effect_dur(efftype_id(row.status)) == 85_turns); }
        const auto health = m.get_hp();
        saves.capture(row.stage + "_hit");
        for (auto turn = 0; turn < 10; ++turn) { pass_turn(m); }
        CHECK(m.get_hp() == health);
        if (!row.status.empty()) { CHECK(m.get_effect_dur(efftype_id(row.status)) == 75_turns); }
        saves.capture(row.stage + "_later");
    }
}

/// Lasting damage comes from the effect that a spell leaves. The save keeps its
/// duration and intensity, and no damage per turn. Acid takes 1 health with a
/// chance of (10 + 10 * (intensity - 1))% each turn. Follow one splash to its
/// end, then count 2000 turns at the highest intensity, 5, where half of them hurt.
auto effect_damage(const native_saves& saves, const tripoint_bub_ms& origin) -> void {
    const auto corroding = efftype_id("corroding");
    const auto target = origin + point(3, 0);
    clear_yard(origin);
    auto& m = place_idle("mon_zombie", target);
    saves.capture("acid_before");
    cast("spell_trap_tripwire_acid", target);
    const auto lost = m.get_hp_max() - m.get_hp();
    CHECK(lost >= 13);
    CHECK(lost <= 27);
    CHECK(get_map().get_field_intensity(target, fd_acid) == 3);
    // The pool would hurt the zombie again, so keep only the effect.
    get_map().remove_field(target, fd_acid);
    REQUIRE(m.has_effect(corroding));
    const auto length = m.get_effect_dur(corroding);
    CHECK(length >= 5_turns);
    CHECK(length <= 10_turns);
    CHECK(m.get_effect(corroding).get_intensity() == to_turns<int>(length) / 5 + 1);
    saves.capture("acid_hit");
    auto turns = 0;
    while (m.has_effect(corroding) && turns < 20) {
        const auto health = m.get_hp();
        pass_turn(m);
        ++turns;
        CHECK(health - m.get_hp() >= 0);
        CHECK(health - m.get_hp() <= 1);
    }
    CHECK_FALSE(m.has_effect(corroding));
    saves.capture("acid_out");

    m.add_effect(corroding, 30_turns);
    auto hurt = 0;
    for (auto turn = 0; turn < 2000; ++turn) {
        m.set_hp(m.get_hp_max());
        m.get_effect(corroding).set_duration(30_turns);
        REQUIRE(m.get_effect(corroding).get_intensity() == 5);
        pass_turn(m);
        hurt += m.get_hp_max() - m.get_hp();
    }
    CHECK(hurt > 850);
    CHECK(hurt < 1150);
}

/// min_accuracy 100 means that nothing is missed. It gives no critical hits: a spell
/// deals 90% to 110% of its damage. Shock a zombie 100 times for 25 to 40.
auto sure_hits(const native_saves& saves, const tripoint_bub_ms& origin) -> void {
    const auto id = std::string("spell_trap_tripwire_shock");
    const auto target = origin + point(3, 0);
    CHECK(spell(spell_id(id)).accuracy() == 100);
    CHECK(spell(spell_id("jolt")).accuracy() == -1);
    clear_yard(origin);
    auto& m = place_idle("mon_zombie", target);
    saves.capture("shock_before");
    for (auto n = 0; n < 100; ++n) {
        CAPTURE(n);
        m.set_hp(m.get_hp_max());
        cast(id, target);
        const auto lost = m.get_hp_max() - m.get_hp();
        CHECK(lost >= 22);
        CHECK(lost <= 44);
        CHECK(m.has_effect(efftype_id("stunned")));
        if (n == 0) { saves.capture("shock_hit"); }
    }
}

/// A WONDER spell casts one of its extra effects and never its own. The shaman's list
/// names a grasp 4 times, a healing 3 times and a crocodile once, and each entry has
/// the same chance. Save the first cast with each outcome and count 400 casts.
auto wonder(const native_saves& saves, const tripoint_bub_ms& origin) -> void {
    clear_yard(origin);
    auto& here = get_map();
    auto& who = get_avatar();
    const auto target = origin + point(4, 0);
    const auto torso = bodypart_id("torso");
    const auto beast = mtype_id("mon_crocodile");
    auto& m = place_idle("mon_zombie", target);
    who.set_all_parts_hp_cur(40);
    saves.capture("wonder_before");
    auto grasps = 0;
    auto heals = 0;
    auto beasts = 0;
    for (auto n = 0; n < 400; ++n) {
        CAPTURE(n);
        m.clear_effects();
        m.set_hp(m.get_hp_max());
        who.set_all_parts_hp_cur(40);
        cast("spell_shaman_base", target);
        const auto grasped = m.has_effect(efftype_id("entangled"));
        CHECK((m.get_hp() < m.get_hp_max()) == grasped);
        const auto healed = who.get_part_hp_cur(torso) != 40;
        CHECK(who.get_part_hp_cur(torso) == (healed ? 48 : 40));
        auto summoned = 0;
        for (const auto& p : here.points_in_radius(target, 2)) {
            const auto* const c = g->critter_at<monster>(p);
            if (c != nullptr && c->type->id == beast) {
                CHECK(c->friendly == 0);
                ++summoned;
            }
        }
        REQUIRE((grasped ? 1 : 0) + (healed ? 1 : 0) + summoned == 1);
        if (grasped && ++grasps == 1) { saves.capture("wonder_grasp"); }
        if (healed && ++heals == 1) { saves.capture("wonder_heal"); }
        if (summoned == 1 && ++beasts == 1) { saves.capture("wonder_beast"); }
        for (const auto& p : here.points_in_radius(target, 2)) {
            auto* const c = g->critter_at<monster>(p);
            if (c != nullptr && c->type->id == beast) { g->remove_zombie(*c); }
        }
    }
    // Five standard deviations around 200, 150 and 50.
    CHECK(grasps > 150);
    CHECK(grasps < 250);
    CHECK(heals > 100);
    CHECK(heals < 200);
    CHECK(beasts > 16);
    CHECK(beasts < 84);
}

/// A blast, a cone and a line reach the wall that stops them and nothing behind it.
/// Each spell leaves a field on every tile that it reaches. The blast is aimed behind
/// the wall, so it starts on the last free tile. The caster's own tile stays clean.
auto walls(const native_saves& saves, const tripoint_bub_ms& origin) -> void {
    struct sample {
        std::string stage;
        std::string id;
        field_type_id field;
        int intensity;
    };
    const auto cases = std::array{
        sample{.stage = "blast", .id = "acid_bomb", .field = fd_acid, .intensity = 1},
        sample{.stage = "cone", .id = "cone_cold", .field = fd_cold_air2, .intensity = 2},
        sample{.stage = "line", .id = "lightning_bolt", .field = fd_electricity, .intensity = 1}};
    auto& here = get_map();
    for (const auto& row : cases) {
        CAPTURE(row.stage);
        clear_yard(origin);
        for (auto y = -2; y <= 2; ++y) { here.ter_set(origin + point(3, y), ter_id("t_wall")); }
        here.build_map_cache(0);
        saves.capture(row.stage + "_before");
        cast(row.id, origin + point(5, 0));
        auto reached = 0;
        for (const auto& p : here.points_in_radius(origin, 15)) {
            const auto intensity = here.get_field_intensity(p, row.field);
            if (intensity == 0) { continue; }
            CAPTURE(p);
            ++reached;
            CHECK(intensity == row.intensity);
            CHECK(p.x() <= origin.x() + 3);
        }
        CHECK(here.get_field_intensity(origin + point(2, 0), row.field) == row.intensity);
        CHECK(here.get_field_intensity(origin + point(3, 0), row.field) == row.intensity);
        CHECK(here.get_field_intensity(origin, row.field) == 0);
        // An odd line width adds one row on the clockwise side, next to the caster too.
        if (row.stage == "line") {
            CHECK(reached == 7);
            for (auto x = 0; x <= 3; ++x) {
                CHECK(here.get_field_intensity(origin + point(x, 1), row.field) == 1);
            }
        }
        saves.capture(row.stage + "_after");
    }
}

/// A spell affects a pet only if it lists "ally", and the caster only if it lists "self".
/// Stand a pet between the caster and a zombie and compare who is hurt by three areas.
/// Then heal all three: one spell takes allies only, the other the caster as well.
auto allies(const native_saves& saves, const tripoint_bub_ms& origin) -> void {
    struct sample {
        std::string stage;
        std::string id;
        bool pet;
        bool self;
    };
    const auto cases = std::array{
        sample{.stage = "hostile", .id = "druid_veggrasp", .pet = false, .self = false},
        sample{.stage = "everyone", .id = "gravity_well", .pet = true, .self = true},
        sample{.stage = "others", .id = "jolt", .pet = true, .self = false}};
    auto& who = get_avatar();
    const auto close = origin + point(2, 0);
    const auto distant = origin + point(3, 0);
    for (const auto& row : cases) {
        CAPTURE(row.stage);
        clear_yard(origin);
        auto& pet = place_idle("mon_dog", close);
        pet.make_pet();
        auto& foe = place_idle("mon_zombie", distant);
        const auto health = who.get_hp();
        saves.capture(row.stage + "_before");
        cast(row.id, distant);
        CHECK(foe.get_hp() < foe.get_hp_max());
        CHECK((pet.get_hp() < pet.get_hp_max()) == row.pet);
        CHECK_FALSE(pet.has_effect(efftype_id("entangled")));
        CHECK((who.get_hp() < health) == row.self);
        saves.capture(row.stage + "_after");
    }
    clear_yard(origin);
    auto& pet = place_idle("mon_dog", close);
    pet.make_pet();
    auto& foe = place_idle("mon_zombie", distant);
    pet.set_hp(10);
    foe.set_hp(40);
    who.set_all_parts_hp_cur(40);
    saves.capture("mend_before");
    for (const auto& p : {origin, close, distant}) { cast("druidic_healing", p); }
    CHECK(who.get_part_hp_cur(bodypart_id("torso")) == 40);
    CHECK(pet.get_hp() == 14);
    CHECK(foe.get_hp() == 40);
    saves.capture("mend_allies");
    for (const auto& p : {origin, close, distant}) { cast("light_healing", p); }
    CHECK(who.get_part_hp_cur(bodypart_id("torso")) == 48);
    CHECK(pet.get_hp() == 22);
    CHECK(foe.get_hp() == 40);
    saves.capture("mend_all");
}

/// A conjured weapon goes into empty hands and counts its turns down on the item. With
/// full hands the next one goes into the bag. Save both one turn before the first one
/// ends, after it has gone, and after the weapon has left the hands empty again.
auto conjured(const native_saves& saves, const tripoint_bub_ms& origin) -> void {
    clear_yard(origin);
    auto& who = get_avatar();
    const auto whip = itype_id("tentacle_whip");
    const auto fists = itype_id("stonefist");
    const auto pass = [&](const auto turns) {
        for (auto turn = 0; turn < turns; ++turn) {
            calendar::turn += 1_turns;
            who.process_items();
        }
    };
    const auto left = [&]() -> int {
        return static_cast<int>(who.primary_weapon().get_var("ethereal", 0.0));
    };
    REQUIRE_FALSE(who.is_armed());
    saves.capture("conjure_before");
    cast("vicious_tentacle", origin);
    REQUIRE(who.primary_weapon().typeId() == whip);
    CHECK(who.primary_weapon().has_flag(flag_id("ETHEREAL_ITEM")));
    CHECK(left() == 7500);
    saves.capture("conjure_held");
    cast("stonefist", origin);
    CHECK(who.primary_weapon().typeId() == whip);
    CHECK(who.amount_of(fists) == 1);
    saves.capture("conjure_bag");
    pass(3999);
    CHECK(who.amount_of(fists) == 1);
    CHECK(left() == 3501);
    saves.capture("conjure_last");
    pass(1);
    CHECK(who.amount_of(fists) == 0);
    CHECK(left() == 3500);
    saves.capture("conjure_gone");
    pass(3499);
    REQUIRE(who.primary_weapon().typeId() == whip);
    CHECK(left() == 1);
    pass(1);
    CHECK_FALSE(who.is_armed());
    CHECK(who.amount_of(whip) == 0);
    saves.capture("conjure_after");
}

/// Use --mods=MagicalNights. Cast real spells at level 0 with average intelligence, so
/// that no bonus changes them, and save the world before and after each rule: damage over
/// time, accuracy, WONDER, walls, allies and conjured weapons.
TEST_CASE_METHOD(native_saves, "rusty_twilight_spell_rules", "[.][crt_native_spell_rules]") {
    REQUIRE(spell_id("druid_veggrasp").is_valid());
    prepare("CRT Arcanist", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    const auto origin = get_avatar().bub_pos();
    REQUIRE(get_avatar().get_int() == 8);
    const auto roll = rng_scope{2654435761U};
    unused_dot(*this, origin);
    effect_damage(*this, origin);
    sure_hits(*this, origin);
    wonder(*this, origin);
    walls(*this, origin);
    allies(*this, origin);
    conjured(*this, origin);
}

} // namespace
#endif
