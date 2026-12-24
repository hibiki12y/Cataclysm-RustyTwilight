#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "bionics.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"
#    include "units_energy.h"
#    include "units_volume.h"

#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto torso = bodypart_str_id("torso");
const auto mouth = bodypart_str_id("mouth");

auto power() -> int { return units::to_joule(get_avatar().get_power_level()); }

auto id_of(const std::string& name) -> bionic_id { return bionic_id(name); }

/// Remove implants, effects and needs, give 500 kJ of space with 200 kJ in it, and set the clock.
auto rest() -> void {
    auto& who = get_avatar();
    calendar::turn = calendar::turn_zero + 2_days + 12_hours + 100_turns;
    who.clear_bionics();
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
    who.set_rad(0);
    who.set_healthy(0);
    who.set_healthy_mod(0);
    who.set_all_parts_hp_to_max();
    who.set_stamina(who.get_stamina_max());
    who.set_moves(0);
    who.set_max_power_level(500_kJ);
    who.set_power_level(200_kJ);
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

auto needs(const std::string& stage) -> void {
    const auto rates = get_avatar().calc_needs_rates();
    WARN(
        stage << ": hunger rate " << rates.hunger << ", thirst rate " << rates.thirst
              << ", mouth resist " << get_avatar().get_env_resist(mouth.id()) << ", eyes resist "
              << get_avatar().get_env_resist(bodypart_str_id("eyes").id()));
}

auto activate(const std::string& name) -> void {
    auto& who = get_avatar();
    const auto before = power();
    const auto moves = who.get_moves();
    const auto ok = who.activate_bionic(who.get_bionic_state(id_of(name)));
    WARN(
        "activate " << name << " ok " << ok << ", cost " << before - power() << " J, moves "
                    << moves - who.get_moves() << ", powered "
                    << who.get_bionic_state(id_of(name)).powered << ", charge_timer "
                    << who.get_bionic_state(id_of(name)).charge_timer);
}

auto passive(const native_saves& saves) -> void {
    auto& who = get_avatar();
    rest();
    needs("no implants");
    saves.capture("plain");
    who.add_bionic(id_of("bio_recycler"));
    needs("recycler");
    CHECK(who.calc_needs_rates().hunger == Approx(0.5));
    CHECK(who.calc_needs_rates().thirst == Approx(0.5));
    CHECK(who.get_env_resist(mouth.id()) == 0);
    who.add_bionic(id_of("bio_purifier"));
    CHECK(who.has_bionic(id_of("bio_purifier_active")));
    needs("recycler and purifier");
    CHECK(who.get_env_resist(mouth.id()) == 7);
    saves.capture("passive");
}

/// Each switched device alone: the cost to switch on and the power of each later turn.
auto upkeep(const native_saves& saves) -> void {
    auto& who = get_avatar();
    for (const auto* name : {"bio_purifier_active", "bio_radscrubber", "bio_leukocyte"}) {
        rest();
        who.add_bionic(id_of(name));
        activate(name);
        auto at = power();
        const auto react = std::string(name) == "bio_leukocyte" ? 5 : 10;
        for (auto turn = 1; turn <= 3; ++turn) {
            pass_turns(1);
            // The first turn after switching on is free.
            CHECK(at - power() == (turn == 1 ? 0 : react));
            WARN(name << " turn " << turn << " used " << at - power() << " J");
            at = power();
        }
    }
    rest();
    who.add_bionic(id_of("bio_purifier"));
    activate("bio_purifier_active");
    needs("purifier active");
    CHECK(who.get_env_resist(mouth.id()) == 15);
    saves.capture("purifier_on");

    rest();
    who.add_bionic(id_of("bio_radscrubber"));
    who.set_rad(35);
    activate("bio_radscrubber");
    saves.capture("radscrubber_on");
    const auto before = power();
    pass_turns(600);
    WARN("radscrubber: rad " << who.get_rad() << " after 600 s, used " << before - power() << " J");
    CHECK(who.get_rad() == 25);
    CHECK(before - power() == 5990);
    saves.capture("radscrubber_10min");

    for (const auto with : {false, true}) {
        rest();
        if (with) {
            who.add_bionic(id_of("bio_leukocyte"));
            activate("bio_leukocyte");
            saves.capture("leukocyte_on");
        }
        const auto start = power();
        for (auto half = 1; half <= 4; ++half) {
            pass_turns(1800);
            WARN(
                "leukocyte " << with << " half hour " << half << ": healthy " << who.get_healthy()
                             << " healthy_mod " << who.get_healthy_mod() << " used "
                             << start - power() << " J");
        }
        if (with) {
            CHECK(who.get_healthy() == Approx(1.15496).margin(0.0001));
            CHECK(who.get_healthy_mod() == Approx(-197.76).margin(0.001));
            CHECK(start - power() == 35995);
            saves.capture("leukocyte_2h");
        }
    }
}

auto filter(const native_saves& saves) -> void {
    auto& who = get_avatar();
    rest();
    who.add_bionic(id_of("bio_blood_filter"));
    const auto ids = {"poison",  "badpoison", "fungus",     "bloodworms", "dermatik", "stung",
                      "pkill1",  "pkill_l",   "drunk",      "cig",        "weed_high", "visuals",
                      "datura",  "iodine",    "adrenaline", "meth",       "antitoxin", "shakes",
                      "formication", "tapeworm", "took_xanax", "cocaine_high"};
    for (const auto* name : ids) { who.add_effect(efftype_id(name), 30_minutes); }
    who.set_painkiller(40);
    who.set_stim(25);
    const auto list = [&](const std::string& stage) {
        for (const auto* name : ids) {
            const auto id = efftype_id(name);
            if (who.has_effect(id)) {
                WARN(
                    stage << " " << name << " " << to_turns<int>(who.get_effect_dur(id))
                          << " s");
            }
        }
        WARN(stage << " painkiller " << who.get_painkiller() << " stim " << who.get_stim());
    };
    list("before filter");
    saves.capture("filter_before");
    activate("bio_blood_filter");
    list("after filter");
    CHECK(who.get_painkiller() == 0);
    CHECK(who.get_stim() == 0);
    for (const auto* name : {"antitoxin", "shakes", "formication", "tapeworm"}) {
        CHECK(who.has_effect(efftype_id(name)));
    }
    for (const auto* name : {"poison", "bloodworms", "drunk", "adrenaline", "took_xanax"}) {
        CHECK_FALSE(who.has_effect(efftype_id(name)));
    }
    saves.capture("filter_after");
    pass_turns(1);
    list("one turn after filter");
    WARN(
        "comedown " << who.has_effect(efftype_id("adrenaline_comedown")) << " "
                    << to_turns<int>(who.get_effect_dur(efftype_id("adrenaline_comedown"))));
    saves.capture("filter_next_turn");
}

/// BN asks before it takes water, and a test answers no. So this measures the refusals, the size
/// of the corpses and the saved form of the water that is left.
auto water(const native_saves& saves) -> void {
    auto& who = get_avatar();
    auto& here = get_map();
    for (const auto* name : {"mon_zombie", "mon_dog", "mon_squirrel", "mon_secubot"}) {
        const auto body = item::make_corpse(mtype_id(name));
        WARN(
            "corpse " << name << " " << units::to_milliliter(body->volume()) << " ml, water "
                      << body->volume() / 500_ml);
    }
    rest();
    who.add_bionic(id_of("bio_water_extractor"));
    here.i_clear(who.bub_pos());
    activate("bio_water_extractor");
    CHECK(power() == 200000);
    saves.capture("water_no_corpse");
    here.add_item_or_charges(who.bub_pos(), item::make_corpse(mtype_id("mon_zombie")));
    saves.capture("water_corpse");
    activate("bio_water_extractor");
    for (auto* it : here.i_at(who.bub_pos())) {
        if (it->is_corpse()) {
            WARN("after refusal remaining_water '" << it->get_var("remaining_water") << "'");
            it->set_var("remaining_water", 5);
        }
    }
    saves.capture("water_left_5");
    here.i_clear(who.bub_pos());
}

/// Call the real hourly chances each second until one device acts, then measure what it did.
/// The number of seconds depends on the seed. The effect and its duration do not.
auto faults(const native_saves& saves) -> void {
    auto& who = get_avatar();
    const auto until = [&](const std::string& name, const std::string& effect) {
        rest();
        who.add_bionic(id_of(name));
        const auto id = efftype_id(effect);
        auto seconds = 0;
        while (!who.has_effect(id) && seconds < 2'000'000) {
            calendar::turn += 1_turns;
            who.set_moves(0);
            who.suffer();
            ++seconds;
        }
        REQUIRE(who.has_effect(id));
        WARN(
            name << " acted after " << seconds << " s: pain " << who.get_pain() << ", power used "
                 << 200000 - power() << " J, moves " << who.get_moves());
        for (const auto& bp : who.get_all_body_parts(true)) {
            if (who.has_effect(id, bp.id())) {
                WARN(
                    effect << " on " << bp.id().str() << " "
                           << to_turns<int>(who.get_effect_dur(id, bp.id())) << " s");
            }
        }
        if (who.has_effect(id, bodypart_str_id::NULL_ID())) {
            WARN(effect << " " << to_turns<int>(who.get_effect_dur(id)) << " s");
        }
        who.reset();
        WARN(
            "bonus str " << who.get_str_bonus() << " dex " << who.get_dex_bonus() << " per "
                         << who.get_per_bonus() << " int " << who.get_int_bonus() << " speed "
                         << who.get_speed_bonus());
        saves.capture("fault_" + name.substr(4));
    };
    until("bio_itchy", "formication");
    until("bio_shakes", "shakes");
    until("bio_spasm", "downed");
    WARN(
        "spasm stunned "
        << to_turns<int>(who.get_effect_dur(efftype_id("stunned"))) << " s");
    until("bio_trip", "visuals");
    CHECK(to_turns<int>(who.get_effect_dur(efftype_id("visuals"))) == 600);
    until("bio_glowy", "glowy_led");
    WARN("glowy active_light " << who.active_light());

    rest();
    who.add_bionic(id_of("bio_dis_shock"));
    auto seconds = 0;
    while (who.get_pain() == 0 && seconds < 2'000'000) {
        calendar::turn += 1_turns;
        who.set_moves(0);
        who.suffer();
        ++seconds;
    }
    WARN(
        "bio_dis_shock acted after " << seconds << " s: pain " << who.get_pain() << ", moves "
                                     << who.get_moves() << ", power used " << 200000 - power()
                                     << " J");
    CHECK(power() == 190000);
    saves.capture("fault_dis_shock");
}

/// The faulty devices that only have data: encumbrance, slots and social values.
auto data_faults(const native_saves& saves) -> void {
    auto& who = get_avatar();
    rest();
    for (const auto* name :
         {"bio_nostril", "bio_pokedeye", "bio_stiff", "bio_thumbs", "bio_deformity", "bio_voice",
          "bio_grossfood", "bio_sleep_shutdown"}) {
        who.add_bionic(id_of(name));
    }
    who.reset_encumbrance();
    who.worn.clear();
    who.reset_encumbrance();
    for (const auto& bp : who.get_all_body_parts()) {
        const auto value = who.encumb(bp.id());
        if (value != 0) { WARN("data faults encumbrance " << bp.id().str() << " " << value); }
    }
    CHECK(who.encumb(torso) == 10);
    CHECK(who.encumb(bodypart_str_id("eyes")) == 10);
    saves.capture("data_faults");
}

/// Let the installation of a simple device fail badly many times. Each failure adds one device.
auto failures() -> void {
    auto& who = get_avatar();
    rest();
    who.clear_bionics();
    auto count = 0;
    for (auto i = 0; i < 200; ++i) {
        const auto before = who.my_bionics->size();
        who.bionics_install_failure("NOT_MED", 10, -100, 1.0F);
        who.set_all_parts_hp_to_max();
        if (who.my_bionics->size() == before) { break; }
        WARN("failure adds " << who.my_bionics->back().id.str());
        ++count;
    }
    WARN("faulty devices added " << count);
    CHECK(count == 21);
}

/// Save survivors with the survival devices and the faulty devices, before and after they act,
/// so that CRT can import them.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_bionic_survival", "[.][crt_native_bionic_survival]") {
    prepare("CRT Implants");
    set_time(calendar::turn_zero + 12_hours + 100_turns);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    get_avatar().unset_mutation(trait_id("DEBUG_STORAGE"));
    passive(*this);
    upkeep(*this);
    filter(*this);
    water(*this);
    faults(*this);
    data_faults(*this);
    failures();
}

} // namespace
#endif
