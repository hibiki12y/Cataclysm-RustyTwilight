#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../map_helpers.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "cata_utility.h"
#    include "effect.h"
#    include "event/kill_tracker.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monattack.h"
#    include "mondeath.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <functional>
#    include <map>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto midday() -> time_point { return calendar::turn_zero + 100_days + 12_hours; }

/// A fresh room of 17 by 17 open tiles of one terrain, without walls near the survivor.
auto arena(const native_saves& saves, const std::string& ground) -> void {
    disable_mapgen = true;
    saves.prepare("CRT Exorcist");
    set_time(midday());
    use_real_mapgen();
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    for (auto y = -8; y <= 8; ++y) {
        for (auto x = -8; x <= 8; ++x) {
            const auto p = who.bub_pos() + point(x, y);
            get_map().ter_set(p, ter_id(ground));
            get_map().furn_set(p, furn_id("f_null"));
            get_map().i_clear(p);
        }
    }
    who.set_all_parts_hp_to_max();
    who.set_moves(0);
    // The walls of the room are gone, so sight needs new caches.
    get_map().build_map_cache(who.bub_pos().z());
}

auto spawn(const std::string& id, const point& offset) -> monster& {
    auto* const mon = g->place_critter_at(mtype_id(id), get_avatar().bub_pos() + offset);
    REQUIRE(mon != nullptr);
    return *mon;
}

/// The monsters and the changed terrain around the survivor, as offsets from him.
auto census(const std::string& when) -> void {
    auto& who = get_avatar();
    auto& here = get_map();
    auto text = std::string{};
    for (monster& m : g->all_monsters()) {
        if (m.is_dead()) { continue; }
        const auto d = m.bub_pos() - who.bub_pos();
        text += m.type->id.str() + "(" + std::to_string(d.x()) + "," + std::to_string(d.y())
              + ") hp " + std::to_string(m.get_hp()) + " speed " + std::to_string(m.get_speed())
              + " friendly " + std::to_string(m.friendly);
        for (const auto* effect : {"command_buff", "grown_of_fuse", "raising"}) {
            const auto id = efftype_id(effect);
            if (m.has_effect(id)) {
                text += " " + std::string(effect) + " "
                      + std::to_string(to_seconds<int>(m.get_effect_dur(id))) + " s intensity "
                      + std::to_string(m.get_effect_int(id));
            }
        }
        text += "; ";
    }
    auto ter = std::map<std::string, int>{};
    for (auto y = -8; y <= 8; ++y) {
        for (auto x = -8; x <= 8; ++x) { ter[here.ter(who.bub_pos() + point(x, y)).id().str()]++; }
    }
    for (const auto& [id, n] : ter) { text += id + " x" + std::to_string(n) + "; "; }
    WARN(when << ": " << text);
}

auto count_zombies() -> int {
    auto n = 0;
    for (monster& m : g->all_monsters()) {
        n += !m.is_dead() && m.type->id == mtype_id("mon_zombie") ? 1 : 0;
    }
    return n;
}

/// Put a body on the ground, as BN makes it when the monster dies.
auto body(const point& offset, const int damage = 0) -> item& {
    const auto p = get_avatar().bub_pos() + offset;
    auto corpse = item::make_corpse(mtype_id("mon_zombie"), calendar::turn);
    corpse->set_damage(damage);
    auto& placed = *corpse;
    get_map().add_item_or_charges(p, std::move(corpse));
    return placed;
}

auto stats(const std::string& when, monster& m) -> void {
    m.reset();
    // A monster takes the attribute changes of its effects when it processes them.
    m.process_effects();
    WARN(when << " speed " << m.get_speed() << " base " << m.get_speed_base() << " hit "
              << m.get_hit() << " dodge " << m.get_dodge() << " bash bonus " << m.get_bash_bonus()
              << " hp " << m.get_hp() << "/" << m.get_hp_max());
}

/// RESURRECT charges first and raises a body when the charge reaches its score.
auto raising(const native_saves& saves) -> void {
    for (const auto damage : {0, 1000, 2000, 3000}) {
        arena(saves, "t_dirt");
        auto& necro = spawn("mon_zombie_necro", point(5, 0));
        auto& corpse = body(point(5, 3), damage);
        const auto level = corpse.damage_level(4);
        auto text = std::string{};
        auto uses = 0;
        while (count_zombies() == 0 && uses < 100) {
            necro.set_moves(100);
            const auto result = mattack::resurrect(&necro);
            ++uses;
            text += std::to_string(result) + ":"
                  + std::to_string(necro.get_effect_int(efftype_id("raising"))) + " ";
        }
        WARN("damage " << damage << " level " << level << " uses " << uses << " " << text);
        stats("necro after raising", necro);
        for (monster& m : g->all_monsters()) {
            if (m.type->id == mtype_id("mon_zombie")) { stats("risen", m); }
        }
    }
}

/// Measure the support attacks of BN: raising bodies, the command buff, the generator, fusion and
/// the evolving strike. The saves hold the bodies and monsters before and after, with the raising
/// charge and the timed buff, so CRT can import and continue them. A pinned seed fixes the draws.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_combat_support_attacks",
    "[.][crt_native_combat_support_attacks]") {
    // Without this, revive_corpse refuses, as during the first turn of a new game.
    const auto started = restore_on_out_of_scope<bool>(g->new_game);
    g->new_game = false;
    arena(*this, "t_dirt");
    const auto roll = rng_scope{2654435761U};
    raising(*this);

    arena(*this, "t_dirt");
    {
        auto& necro = spawn("mon_zombie_necro", point(5, 0));
        body(point(5, 3));
        body(point(-5, 0));
        // Behind a wall, out of the sight of the necromancer.
        for (auto y = -8; y <= 8; ++y) {
            get_map().ter_set(get_avatar().bub_pos() + point(7, y), ter_id("t_wall"));
        }
        body(point(8, 0));
        get_map().build_map_cache(get_avatar().bub_pos().z());
        necro.set_moves(100);
        census("resurrect_before");
        capture("resurrect_before");
        mattack::resurrect(&necro);
        census("resurrect_charging");
        capture("resurrect_charging");
        for (auto i = 0; i < 100 && count_zombies() == 0; ++i) {
            necro.set_moves(100);
            mattack::resurrect(&necro);
        }
        census("resurrect_after");
        for (const auto& p : get_map().points_in_radius(get_avatar().bub_pos(), 8)) {
            for (const auto* it : get_map().i_at(p)) {
                const auto d = p - get_avatar().bub_pos();
                WARN("body left at " << d.x() << "," << d.y() << " " << it->typeId().str());
            }
        }
        WARN("kills of mon_zombie " << g->get_kill_tracker().kill_count(mtype_id("mon_zombie")));
        capture("resurrect_after");
    }

    arena(*this, "t_dirt");
    {
        auto& master = spawn("mon_zombie_master", point(5, 0));
        auto& near = spawn("mon_zombie", point(5, 2));
        auto& edge = spawn("mon_zombie", point(-8, 0));
        stats("ally before buff", near);
        master.anger = 100;
        master.set_dest(get_avatar().bub_pos());
        master.set_moves(100);
        census("buff_before");
        capture("buff_before");
        const auto result = mattack::command_buff(&master);
        census("buff_after returned " + std::to_string(result));
        capture("buff_after");
        stats("ally with buff", near);
        stats("far ally with buff", edge);
        stats("master", master);
        auto lasted = 0;
        while (near.has_effect(efftype_id("command_buff")) && lasted < 1000) {
            calendar::turn += 1_turns;
            near.process_effects();
            ++lasted;
        }
        WARN("buff gone after " << lasted << " turns of processing");
        mattack::command_buff(&master);
        for (auto turn = 1; turn <= 260; ++turn) {
            calendar::turn += 1_turns;
            near.process_effects();
            const auto left = near.has_effect(efftype_id("command_buff"));
            if (turn == 60) {
                mattack::command_buff(&master);
                WARN("second buff at turn 60 leaves "
                     << to_seconds<int>(edge.get_effect_dur(efftype_id("command_buff"))) << " s on "
                     << "a zombie that did not count down, "
                     << to_seconds<int>(near.get_effect_dur(efftype_id("command_buff")))
                     << " s on one that did");
            }
            if (!left) {
                WARN("buff gone after turn " << turn);
                break;
            }
        }
        stats("ally after buff", near);
    }

    arena(*this, "t_dirt");
    {
        auto& generator = spawn("mon_generator", point(5, 0));
        generator.set_hp(100);
        capture("generator_before");
        for (auto turn = 0; turn < 600; ++turn) {
            calendar::turn += 1_turns;
            generator.set_moves(100);
            mattack::generator(&generator);
        }
        WARN("generator hp 100 after 600 turns of use " << generator.get_hp());
        capture("generator_after");
    }

    arena(*this, "t_dirt");
    {
        auto& devourer = spawn("mon_devourer", point(2, 0));
        devourer.set_hp(50);
        auto& food = spawn("mon_zombie", point(3, 0));
        food.set_hp(30);
        devourer.set_dest(get_avatar().bub_pos());
        devourer.anger = 100;
        devourer.set_moves(200);
        stats("devourer before", devourer);
        census("fuse_before");
        capture("fuse_before");
        const auto result = mattack::zombie_fuse(&devourer);
        g->cleanup_dead();
        census("fuse_after returned " + std::to_string(result) + " moves "
               + std::to_string(devourer.get_moves()));
        stats("devourer after", devourer);
        capture("fuse_after");
        for (auto i = 0; i < 12; ++i) {
            auto& next = spawn("mon_zombie", point(3, 0));
            devourer.set_dest(get_avatar().bub_pos());
            devourer.set_moves(200);
            const auto again = mattack::zombie_fuse(&devourer);
            if (!again) { g->remove_zombie(next); }
            g->cleanup_dead();
            stats("fuse " + std::to_string(i + 2) + " returned " + std::to_string(again), devourer);
            WARN(
                "grown_of_fuse intensity " << devourer.get_effect_int(efftype_id("grown_of_fuse")));
            if (!again) { break; }
        }
        capture("fuse_full");
    }

    for (const auto* id : {"mon_leech_root_drone", "mon_leech_root_runner"}) {
        arena(*this, "t_dirt");
        auto& leech = spawn(id, point(4, 0));
        auto& prey = spawn("mon_zombie", point(5, 0));
        prey.set_hp(1);
        leech.friendly = -1;
        leech.set_dest(prey.bub_pos());
        const auto stem = std::string("strike_") + id;
        census(stem + "_before");
        capture(stem + "_before");
        auto uses = 0;
        while (!prey.is_dead() && uses < 50) {
            leech.set_moves(100);
            leech.set_dest(prey.bub_pos());
            const auto result = mattack::evolve_kill_strike(&leech);
            ++uses;
            WARN(id << " use " << uses << " returned " << result << " prey hp " << prey.get_hp()
                    << " moves " << leech.get_moves());
            if (!result) { break; }
        }
        g->cleanup_dead();
        census(stem + "_after");
        WARN(id << " upgrade time " << leech.get_upgrade_time() << " kills of mon_zombie "
                << g->get_kill_tracker().kill_count(mtype_id("mon_zombie")));
        capture(stem + "_after");
    }
}

} // namespace
#endif
