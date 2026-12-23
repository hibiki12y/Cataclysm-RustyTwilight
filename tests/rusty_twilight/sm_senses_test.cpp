#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "ranged.h"
#    include "sounds.h"
#    include "type_id.h"

#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto deaf = efftype_id("deaf");

auto quiet() -> void {
    sounds::reset_sounds();
    sounds::clear_floodfill_que(true);
}

/// Remove the effects, the pain and every worn item, and start at the same clock again.
auto rest() -> void {
    auto& who = get_avatar();
    calendar::turn = calendar::turn_zero + 12_hours + 100_turns;
    who.remove_primary_weapon();
    who.worn.clear();
    who.clear_effects();
    who.process_effects();
    who.set_pain(0);
    who.set_painkiller(0);
    who.set_stim(0);
    who.set_all_parts_hp_to_max();
    who.set_stamina(who.get_stamina_max());
    who.set_moves(1000);
    who.reset_encumbrance();
    quiet();
}

/// Let the survivor hear the sounds that wait, in the way of game::do_turn.
auto listen() -> void {
    get_map().batch_flood_fill_sounds();
    sounds::process_sound_markers(&get_avatar());
}

auto report(const std::string& stage) -> void {
    auto& who = get_avatar();
    WARN(
        stage << ": deaf " << (who.has_effect(deaf) ? to_turns<int>(who.get_effect_dur(deaf)) : -1)
              << " s, intensity " << (who.has_effect(deaf) ? who.get_effect_int(deaf) : 0)
              << ", is_deaf " << who.is_deaf() << ", hearing " << who.hearing_ability()
              << ", passive " << who.get_char_hearing_protection() << ", active "
              << who.get_char_hearing_protection(true) << ", pain " << who.get_pain());
}

auto fire(
    const std::string& gun_id, const std::string& ammo_id, const int shots,
    const std::string& mod = "") -> void {
    auto& who = get_avatar();
    for (auto i = 0; i < shots; ++i) {
        auto gun = item::spawn(gun_id);
        if (!mod.empty()) { gun->put_in(item::spawn(mod)); }
        gun->ammo_set(itype_id(ammo_id), 5);
        who.wield(std::move(gun));
        who.set_moves(1000);
        who.recoil = 0;
        REQUIRE(ranged::fire_gun(who, who.bub_pos() + point(3, 0), 1) == 1);
        // The volume of the shot, from the sound that waits to be processed.
        listen();
        who.remove_primary_weapon();
    }
}

auto wear(const std::string& id) -> void {
    REQUIRE(get_avatar().wear_item(item::spawn(id), false) == nullptr);
    get_avatar().reset_encumbrance();
}

/// Shoot and make loud noises with and without ear protection, and save the deafness that
/// BN gives. A felt volume of 140 dB or more always harms, so these cases use no random result.
/// Also measure the sight and the scent that some traits give.
TEST_CASE_METHOD(native_saves, "rusty_twilight_senses", "[.][crt_native_senses]") {
    prepare("CRT Ears");
    set_time(calendar::turn_zero + 12_hours + 100_turns);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    auto& here = get_map();

    rest();
    report("rested");
    capture("rested");

    for (const auto* id : {"glock_19", "ruger_1022", "tac50"}) {
        auto gun = item::spawn(id);
        const auto ammo = std::string(id) == "glock_19"     ? "9mm"
                          : std::string(id) == "ruger_1022" ? "22_lr"
                                                            : "50bmg";
        gun->ammo_set(itype_id(ammo), 5);
        const auto noise = gun->gun_noise();
        WARN(id << " " << ammo << " noise " << noise.volume);
    }

    rest();
    fire("glock_19", "9mm", 1);
    report("shot_bare");
    CHECK(to_turns<int>(who.get_effect_dur(deaf)) == 29);
    capture("shot_bare");
    fire("glock_19", "9mm", 1);
    report("shot_bare_second");
    CHECK(to_turns<int>(who.get_effect_dur(deaf)) == 58);
    capture("shot_twice");

    rest();
    wear("ear_plugs");
    report("plugs_rested");
    fire("glock_19", "9mm", 1);
    report("shot_plugs");
    CHECK_FALSE(who.has_effect(deaf));
    capture("shot_plugs");
    fire("tac50", "50bmg", 1);
    report("tac50_plugs");
    capture("tac50_plugs");

    rest();
    fire("glock_19", "9mm", 1, "suppressor");
    report("shot_suppressed");
    CHECK_FALSE(who.has_effect(deaf));

    rest();
    fire("tac50", "50bmg", 1);
    report("tac50_bare");

    rest();
    fire("glock_19", "9mm", 8);
    report("eight_shots");
    CHECK(who.is_deaf());
    CHECK(to_turns<int>(who.get_effect_dur(deaf)) == 232);
    capture("deafened");
    // A deaf survivor does not hear, but the ears can still be harmed.
    fire("glock_19", "9mm", 1);
    report("ninth_shot");
    CHECK(to_turns<int>(who.get_effect_dur(deaf)) == 261);
    capture("deafened_again");

    const auto bang = [&](const int distance) {
        sounds::sound(
            {.volume = 180,
             .origin = who.bub_pos() + point(distance, 0),
             .category = sounds::sound_t::combat,
             .description = "a huge boom!"});
        listen();
    };
    for (const auto distance : {1, 3}) {
        rest();
        bang(distance);
        report("boom_bare_" + std::to_string(distance));
        CHECK(who.has_effect(deaf));
        if (distance == 3) { capture("boom_bare"); }
    }
    for (const auto* id : {"ear_plugs", "powered_earmuffs_on", "attached_ear_plugs_off"}) {
        rest();
        wear(id);
        WARN(id << " immune to deaf " << who.is_immune_effect(deaf));
        bang(3);
        report(std::string("boom_") + id);
    }
    rest();
    who.set_mutation(trait_id("DEAF"));
    bang(3);
    report("boom_trait_DEAF");
    who.unset_mutation(trait_id("DEAF"));
    rest();
    who.add_bionic(bionic_id("bio_ears"));
    report("bio_ears");
    CHECK(who.is_immune_effect(deaf));
    bang(3);
    report("boom_bio_ears");
    CHECK_FALSE(who.has_effect(deaf));
    who.clear_bionics();

    // Sight limits.
    const auto sight = [&](const std::string& stage) {
        who.recalc_sight_limits();
        WARN(
            stage << ": sight_range(100) " << who.sight_range(100) << ", sight_range(1) "
                  << who.sight_range(1));
    };
    rest();
    sight("plain");
    who.set_mutation(trait_id("MYOPIC"));
    sight("myopic");
    CHECK(who.sight_range(100) == 4);
    wear("glasses_eye");
    sight("myopic_glasses");
    who.worn.clear();
    who.add_effect(efftype_id("contacts"), 6_days);
    sight("myopic_contacts");
    who.unset_mutation(trait_id("MYOPIC"));

    // Warm and cold monsters in the dark, with infrared sight.
    rest();
    calendar::turn = calendar::turn_zero + 1_hours;
    who.set_mutation(trait_id("INFRARED"));
    who.recalc_sight_limits();
    for (const auto* id : {"mon_zombie", "mon_dog", "mon_secubot"}) {
        auto& target = spawn_test_monster(id, who.bub_pos() + point(2, 0));
        here.invalidate_map_cache(who.bub_pos().z());
        g->reset_light_level();
        g->refresh_player_visibility_cache_if_needed();
        WARN(
            "infrared " << id << " warm " << target.has_flag(MF_WARM) << " seen "
                        << !who.sees_with_specials(target, true).is_null());
        target.die(nullptr);
        g->cleanup_dead();
    }
    who.unset_mutation(trait_id("INFRARED"));
    here.i_clear(who.bub_pos() + point(2, 0));

    // Scent type that mutations give.
    rest();
    who.update_type_of_scent(true);
    WARN("scent type plain " << who.get_type_of_scent().str());
    for (const auto* id : {"FLOWERS", "PROF_FERAL", "SMELLY"}) {
        who.set_mutation(trait_id(id));
        who.update_type_of_scent();
        WARN("scent type with " << id << " " << who.get_type_of_scent().str());
        who.unset_mutation(trait_id(id));
        who.update_type_of_scent(true);
    }
    quiet();
}

} // namespace
#endif
