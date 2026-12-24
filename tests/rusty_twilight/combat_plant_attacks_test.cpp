#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../map_helpers.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monattack.h"
#    include "mondeath.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "timed_event.h"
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
    saves.prepare("CRT Botany");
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

        text += "; ";
    }
    auto ter = std::map<std::string, int>{};
    for (auto y = -8; y <= 8; ++y) {
        for (auto x = -8; x <= 8; ++x) { ter[here.ter(who.bub_pos() + point(x, y)).id().str()]++; }
    }
    for (const auto& [id, n] : ter) { text += id + " x" + std::to_string(n) + "; "; }
    WARN(when << ": " << text);
}

/// One action of one monster, saved before and after.
auto scene(
    const native_saves& saves, const std::string& stage,
    const std::function<auto()->monster&>& setup, const std::function<auto(monster&)->bool>& act)
    -> void {
    arena(saves, "t_dirt");
    auto& mon = setup();
    mon.set_moves(100);
    census(stage + "_before");
    saves.capture(stage + "_before");
    const auto result = act(mon);
    const auto moves = mon.is_dead() ? 0 : mon.get_moves();
    g->cleanup_dead();
    census(stage + "_after returned " + std::to_string(result) + " moves " + std::to_string(moves));
    get_avatar().set_moves(0);
    saves.capture(stage + "_after");
}

auto count(const std::string& id) -> int {
    auto n = 0;
    for (monster& m : g->all_monsters()) {
        n += !m.is_dead() && m.type->id == mtype_id(id) ? 1 : 0;
    }
    return n;
}

auto remove_all(const std::string& id) -> void {
    auto found = std::vector<monster*>{};
    for (monster& m : g->all_monsters()) {
        if (m.type->id == mtype_id(id)) { found.push_back(&m); }
    }
    for (auto* m : found) { g->remove_zombie(*m); }
}

/// How many vines one use of GROW_VINE places, how often VINE spreads, and what GROWPLANTS does
/// to each terrain.
auto frequencies(const native_saves& saves) -> void {
    arena(saves, "t_dirt");
    auto& hub = spawn("mon_creeper_hub", point(5, 0));
    auto placed = std::map<int, int>{};
    for (auto i = 0; i < 4000; ++i) {
        mattack::grow_vine(&hub);
        placed[count("mon_creeper_vine")]++;
        remove_all("mon_creeper_vine");
    }
    for (const auto& [n, times] : placed) {
        WARN("GROW_VINE placed " << n << " in " << times << "/4000");
    }
    for (const auto distance : {1, 2, 3, 6}) {
        arena(saves, "t_dirt");
        auto& parent = spawn("mon_creeper_hub", point(8, 0));
        auto& vine = spawn("mon_creeper_vine", point(8 - distance, 0));
        vine.make_ally(parent);
        vine.set_goal(parent.bub_pos());
        auto grown = 0;
        for (auto i = 0; i < 4000; ++i) {
            mattack::vine(&vine);
            if (count("mon_creeper_vine") > 1) {
                ++grown;
                auto extra = std::vector<monster*>{};
                for (monster& m : g->all_monsters()) {
                    if (m.type->id == mtype_id("mon_creeper_vine") && &m != &vine) {
                        extra.push_back(&m);
                    }
                }
                for (auto* m : extra) { g->remove_zombie(*m); }
            }
        }
        WARN("VINE at distance " << distance << " from the hub grew " << grown << "/4000");
    }
    for (const auto* ground :
         {"t_dirt", "t_grass", "t_floor", "t_underbrush", "t_tree_young", "t_tree", "t_shrub"}) {
        arena(saves, "t_dirt");
        auto& queen = spawn("mon_triffid_queen", point(5, 0));
        auto results = std::map<std::string, int>{};
        for (auto i = 0; i < 1000; ++i) {
            for (const auto& p : get_map().points_in_radius(queen.bub_pos(), 5)) {
                get_map().ter_set(p, ter_id(ground));
            }
            mattack::growplants(&queen);
            for (const auto& p : get_map().points_in_radius(queen.bub_pos(), 5)) {
                if (p == queen.bub_pos()) { continue; }
                const auto ring = rl_dist(p, queen.bub_pos()) <= 3 ? "near " : "far ";
                results[ring + get_map().ter(p).id().str()]++;
            }
        }
        auto text = std::string{};
        for (const auto& [id, n] : results) { text += id + " " + std::to_string(n) + "; "; }
        WARN("GROWPLANTS on " << ground << ", tiles over 1000 calls: " << text);
    }
}

/// Measure the plant attacks and the plant deaths of BN: vines of a hub, linked vine deaths,
/// trees and underbrush, the young triffid, the heartbeat and the heart death. Each action is
/// saved before and after, so CRT can import linked plants and continue. A pinned seed fixes the
/// draws.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_combat_plant_attacks", "[.][crt_native_combat_plant_attacks]") {
    arena(*this, "t_dirt");
    const auto roll = rng_scope{2654435761U};
    frequencies(*this);

    const auto hub_at = [](const point& offset) -> monster& {
        return spawn("mon_creeper_hub", offset);
    };
    const auto vine_at = [](const point& offset, const point& hub) -> monster& {
        auto& vine = spawn("mon_creeper_vine", offset);
        vine.set_goal(get_avatar().bub_pos() + hub);
        return vine;
    };

    scene(
        *this, "grow_vine", [&]() -> monster& { return hub_at(point(5, 0)); },
        [](monster& m) { return mattack::grow_vine(&m); });
    // Two hubs with their vines and one vine far from both. Then the first hub dies.
    scene(
        *this, "kill_vines",
        [&]() -> monster& {
            auto& first = hub_at(point(3, 0));
            hub_at(point(-5, 0));
            vine_at(point(3, 1), point(3, 0));
            vine_at(point(4, 0), point(3, 0));
            vine_at(point(-5, 1), point(-5, 0));
            vine_at(point(-4, 0), point(-5, 0));
            vine_at(point(0, 7), point(3, 0));
            return first;
        },
        [](monster& m) {
            m.die(nullptr);
            return true;
        });
    // The hub, a vine at (3,0), the vine that dies at (4,0), a vine at (4,1) that also touches the
    // vine at (3,0), a vine at (5,-1) that touches only the dying one and a lone vine far away.
    // BN also finds each vine as its own neighbour, so only the dying vine disappears.
    scene(
        *this, "vine_cut",
        [&]() -> monster& {
            hub_at(point(2, 0));
            vine_at(point(3, 0), point(2, 0));
            auto& cut = vine_at(point(4, 0), point(2, 0));
            vine_at(point(5, -1), point(2, 0));
            vine_at(point(4, 1), point(2, 0));
            vine_at(point(0, 7), point(2, 0));
            return cut;
        },
        [](monster& m) {
            m.die(nullptr);
            return true;
        });
    scene(
        *this, "growplants", []() -> monster& { return spawn("mon_triffid_queen", point(5, 0)); },
        [](monster& m) { return mattack::growplants(&m); });
    scene(
        *this, "triffid_growth",
        []() -> monster& { return spawn("mon_triffid_young", point(4, 0)); },
        [](monster& m) { return mattack::triffid_growth(&m); });
    scene(
        *this, "heartbeat_near",
        []() -> monster& { return spawn("mon_triffid_heart", point(3, 0)); },
        [](monster& m) { return mattack::triffid_heartbeat(&m); });
    scene(
        *this, "heartbeat_far",
        []() -> monster& { return spawn("mon_triffid_heart", point(7, 0)); },
        [](monster& m) { return mattack::triffid_heartbeat(&m); });
    scene(
        *this, "heart_death", []() -> monster& { return spawn("mon_triffid_heart", point(3, 0)); },
        [](monster& m) {
            REQUIRE_FALSE(g->timed_events.queued(TIMED_EVENT_ROOTS_DIE));
            m.die(nullptr);
            const auto* const event = g->timed_events.get(TIMED_EVENT_ROOTS_DIE);
            REQUIRE(event);
            WARN("roots die in " << to_seconds<int>(event->when - calendar::turn) << " s");
            return true;
        });
}

} // namespace
#endif
