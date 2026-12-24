#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../map_helpers.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "event/kill_tracker.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "npc.h"
#    include "type_id.h"

#    include <map>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto hallu = efftype_id("hallu");

auto arena(const native_saves& saves) -> void {
    disable_mapgen = true;
    saves.prepare("CRT Visions");
    set_time(calendar::turn_zero + 100_days + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    for (auto y = -12; y <= 12; ++y) {
        for (auto x = -12; x <= 12; ++x) {
            const auto p = who.bub_pos() + point(x, y);
            get_map().ter_set(p, ter_id("t_dirt"));
            get_map().furn_set(p, furn_id("f_null"));
            get_map().i_clear(p);
        }
    }
    who.set_all_parts_hp_to_max();
    who.set_moves(0);
    get_map().build_map_cache(who.bub_pos().z());
}

auto at(const tripoint_bub_ms& p) -> std::string {
    const auto d = p - get_avatar().bub_pos();
    return "(" + std::to_string(d.x()) + "," + std::to_string(d.y()) + ")";
}

/// Ask BN for a hallucination on one tile until it makes a monster. An attempt fails for a vermin
/// kind, which BN does not place, and makes a person once in 100.
auto phantom(const point& offset) -> monster& {
    static auto moved = 0;
    const auto p = get_avatar().bub_pos() + offset;
    for (auto i = 0; i < 100 && g->critter_at<monster>(p, true) == nullptr; ++i) {
        g->spawn_hallucination(p);
        // Move the person away, one tile farther each time, to keep the tile free.
        if (auto* const person = g->critter_at<npc>(p, true); person != nullptr) {
            person->setpos(get_avatar().bub_pos() + point(moved % 20 - 10, 20 + moved / 20));
            ++moved;
        }
    }
    REQUIRE(g->critter_at<monster>(p, true) != nullptr);
    auto& m = *g->critter_at<monster>(p, true);
    REQUIRE(m.is_hallucination());
    return m;
}

auto items_near() -> int {
    auto n = 0;
    for (const auto& p : get_map().points_in_radius(get_avatar().bub_pos(), 3)) {
        n += get_map().i_at(p).size();
    }
    return n;
}

/// Measure the hallucinations of BN: how often the hallu effect makes them, that a blow removes
/// one without body, loot or kill, that their own blows do no harm and whether other monsters
/// aim at them. The stages keep the hallucinations and the hallu effect in the save.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_combat_hallucinations", "[.][crt_native_combat_hallucinations]") {
    const auto roll = rng_scope{2654435761U};

    arena(*this);
    {
        auto& who = get_avatar();
        who.add_effect(hallu, 6_hours);
        auto made = std::map<std::string, int>{};
        auto first = 0;
        auto last = 0;
        auto total = 0;
        auto turns = 0;
        while (who.has_effect(hallu) && turns < 30000) {
            const auto left = to_turns<int>(who.get_effect_dur(hallu));
            calendar::turn += 1_turns;
            who.process_effects();
            who.set_all_parts_hp_to_max();
            ++turns;
            auto found = 0;
            for (monster& m : g->all_monsters()) {
                if (m.is_dead()) { continue; }
                CHECK(m.is_hallucination());
                made[m.type->id.str()]++;
                const auto d = m.bub_pos() - who.bub_pos();
                CHECK(std::abs(d.x()) <= 10);
                CHECK(std::abs(d.y()) <= 10);
                ++found;
                m.die(nullptr);
            }
            g->cleanup_dead();
            if (found > 0) {
                total += found;
                if (first == 0) { first = left; }
                last = left;
            }
        }
        WARN("hallu 21600 turns: gone after "
             << turns << " turns, " << total << " monster hallucinations, duration left at first "
             << first << " and at last " << last);
        auto kinds = std::string{};
        for (const auto& [id, n] : made) { kinds += id + " " + std::to_string(n) + "; "; }
        WARN(made.size() << " kinds: " << kinds);
    }

    arena(*this);
    {
        auto& who = get_avatar();
        who.add_effect(hallu, 6_hours);
        // Full symptoms start below 17280 turns left.
        for (auto i = 0; i < 2; ++i) {
            calendar::turn += 1_turns;
            who.process_effects();
        }
        auto& close = phantom(point(1, 0));
        phantom(point(4, 2));
        phantom(point(-5, -3));
        for (monster& m : g->all_monsters()) {
            m.set_moves(0);
            WARN("hallucination " << m.type->id.str() << " " << at(m.bub_pos()) << " hp "
                                  << m.get_hp() << "/" << m.get_hp_max() << " speed "
                                  << m.get_speed() << " faction " << m.faction.id().str());
        }
        WARN("hallu left " << to_turns<int>(who.get_effect_dur(hallu)) << " turns");
        capture("visions");

        const auto hp = [&]() {
            auto sum = 0;
            for (const auto& bp : who.get_all_body_parts()) { sum += who.get_part_hp_cur(bp.id()); }
            return sum;
        };
        const auto kills_of = []() { return g->get_kill_tracker().monster_kill_count(); };

        // The survivor strikes one away.
        const auto id = close.type->id;
        const auto morale = who.get_morale_level();
        auto blows = 0;
        while (g->critter_at<monster>(who.bub_pos() + point_east, true) != nullptr && blows < 20) {
            who.set_moves(100);
            who.melee_attack(close, false);
            ++blows;
            g->cleanup_dead();
        }
        WARN("removed " << id.str() << " after " << blows << " blows, moves " << who.get_moves()
                        << " items near " << items_near() << " kills " << kills_of()
                        << " npc kills " << g->get_kill_tracker().npc_kill_count() << " morale "
                        << morale << " to " << who.get_morale_level());
        CHECK(blows > 0);
        CHECK(items_near() == 0);
        CHECK(kills_of() == 0);
        capture("struck");

        // Its own blow does no harm and ends it.
        auto attacks = 0;
        auto gone = 0;
        for (auto i = 0; i < 700; ++i) {
            auto& next = phantom(point(1, 0));
            const auto before = hp();
            next.set_moves(100);
            next.melee_attack(who);
            ++attacks;
            gone += next.is_dead();
            CHECK(hp() == before);
            if (!next.is_dead()) { next.die(nullptr); }
            g->cleanup_dead();
        }
        WARN(attacks << " hallucinations attacked, " << gone << " died of it, items near "
                     << items_near() << " kills " << kills_of());
    }

    // Does another monster aim at a hallucination of a hostile kind that is nearer than the
    // survivor? The poly keeps the hallucination mark and gives a kind with a known hate.
    arena(*this);
    {
        auto& who = get_avatar();
        auto& vision = phantom(point(16, 0));
        vision.poly(mtype_id("mon_bee"));
        REQUIRE(vision.is_hallucination());
        auto* const wasp = g->place_critter_at(mtype_id("mon_wasp"), who.bub_pos() + point(10, 0));
        REQUIRE(wasp != nullptr);
        get_map().build_map_cache(who.bub_pos().z());
        wasp->set_moves(100);
        wasp->plan();
        const auto* const target = wasp->attack_target();
        WARN("wasp beside a hallucination bee aims at "
             << at(wasp->move_target()) << " survivor " << (target == &who) << " hallucination "
             << (target == &vision));
        // Only the player sees a hallucination (Creature::sees).
        CHECK_FALSE(wasp->sees(vision));
        CHECK(who.sees(vision));
        CHECK(target != &vision);
        WARN("wasp sees it " << wasp->sees(vision) << ", survivor sees it " << who.sees(vision));
        capture("beside_wasp");
    }
}

} // namespace
#endif
