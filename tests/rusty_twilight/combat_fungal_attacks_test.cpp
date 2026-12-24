#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../map_helpers.h"
#    include "avatar.h"
#    include "cached_options.h"
#    include "calendar.h"
#    include "effect.h"
#    include "fungal_effects.h"
#    include "game.h"
#    include "item.h"
#    include "map/field_type.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monattack.h"
#    include "mondeath.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "options.h"
#    include "type_id.h"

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
    saves.prepare("CRT Mycology");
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

/// The monsters, terrain, furniture and fields around the survivor, as offsets from him.
auto census(const std::string& when) -> void {
    auto& who = get_avatar();
    auto& here = get_map();
    auto text = std::string{};
    for (monster& m : g->all_monsters()) {
        if (m.is_dead()) { continue; }
        const auto d = m.bub_pos() - who.bub_pos();
        text +=
            m.type->id.str() + "(" + std::to_string(d.x()) + "," + std::to_string(d.y()) + ") hp "
            + std::to_string(m.get_hp()) + " friendly " + std::to_string(m.friendly) + "; ";
    }
    auto ter = std::map<std::string, int>{};
    auto furn = std::map<std::string, int>{};
    auto haze = std::map<int, int>{};
    for (auto y = -14; y <= 14; ++y) {
        for (auto x = -14; x <= 14; ++x) {
            const auto p = who.bub_pos() + point(x, y);
            if (std::abs(x) <= 8 && std::abs(y) <= 8) {
                ter[here.ter(p).id().str()]++;
                if (here.has_furn(p)) { furn[here.furn(p).id().str()]++; }
            }
            const auto level = here.get_field_intensity(p, field_type_id("fd_fungal_haze"));
            if (level > 0) { haze[level]++; }
        }
    }
    for (const auto& [id, n] : ter) { text += id + " x" + std::to_string(n) + "; "; }
    for (const auto& [id, n] : furn) { text += id + " x" + std::to_string(n) + "; "; }
    for (const auto& [level, n] : haze) {
        text += "haze " + std::to_string(level) + " x" + std::to_string(n) + "; ";
    }
    for (const auto& bp : who.get_all_body_parts()) {
        if (who.has_effect(efftype_id("spores"), bp.id())) {
            text += "spores " + bp.id().str() + "; ";
        }
    }
    if (who.has_effect(efftype_id("fungus"))) {
        text += "fungus dur "
              + std::to_string(to_seconds<int>(who.get_effect_dur(efftype_id("fungus")))) + " s; ";
    }
    const auto d = who.bub_pos();
    text += "survivor at " + std::to_string(d.x()) + "," + std::to_string(d.y());
    WARN(when << ": " << text);
}

/// The share of trials in which one tile of a terrain is converted by a single fungalization of
/// that tile. The neighbors are plain dirt, or have some fungus on them.
auto conversions(const native_saves& saves) -> void {
    for (const auto flat : {false, true}) {
        fungal_opt.spread_on_flat_tiles_allowed = flat;
        for (const auto* ground :
             {"t_dirt", "t_grass", "t_floor", "t_pavement", "t_shrub", "t_underbrush",
              "t_wall_wood", "t_fence", "t_tree_young", "t_tree"}) {
            for (const auto neighbors : {0, 3, 8}) {
                arena(saves, "t_rock_floor");
                auto& here = get_map();
                const auto p = get_avatar().bub_pos() + point(4, 0);
                auto placed = 0;
                for (const auto& n : here.points_in_radius(p, 1)) {
                    if (n != p && placed < neighbors) {
                        here.ter_set(n, ter_id("t_fungus"));
                        ++placed;
                    }
                }
                auto results = std::map<std::string, int>{};
                const auto trials = 20000;
                auto fe = fungal_effects(*g, here);
                for (auto i = 0; i < trials; ++i) {
                    here.ter_set(p, ter_id(ground));
                    fe.spread_fungus(p);
                    results[here.ter(p).id().str()]++;
                }
                auto text = std::string{};
                for (const auto& [id, n] : results) { text += id + " " + std::to_string(n) + "; "; }
                WARN("spread flat "
                     << flat << " " << ground << " fungus neighbors " << neighbors << " of "
                     << trials << ": " << text);
            }
        }
    }
    fungal_opt.spread_on_flat_tiles_allowed = false;
}

/// Spores per call of the spore attack and of the fungus death on open ground.
auto spore_counts(const native_saves& saves) -> void {
    for (const auto* ground : {"t_dirt", "t_fungus"}) {
        for (const auto death : {false, true}) {
            arena(saves, ground);
            auto& mon = spawn("mon_fungaloid", point(5, 0));
            auto total = 0;
            auto worst = 0;
            auto distant = 0;
            const auto trials = 2000;
            for (auto i = 0; i < trials; ++i) {
                if (death) {
                    mdeath::fungus(mon);
                } else {
                    mattack::fungus(&mon);
                }
                auto count = 0;
                std::vector<monster*> spores;
                for (monster& m : g->all_monsters()) {
                    if (m.type->id == mtype_id("mon_spore")) { spores.push_back(&m); }
                }
                for (auto* s : spores) {
                    ++count;
                    if (rl_dist(s->bub_pos(), mon.bub_pos()) == 2) { ++distant; }
                    g->remove_zombie(*s);
                }
                total += count;
                worst = std::max(worst, count);
                for (const auto& p : get_map().points_in_radius(mon.bub_pos(), 3)) {
                    get_map().ter_set(p, ter_id(ground));
                    get_map().furn_set(p, furn_id("f_null"));
                }
            }
            WARN((death ? "mdeath::fungus" : "attack FUNGUS")
                 << " on " << ground << " spores " << total << " in " << trials << " calls, max "
                 << worst << ", at distance 2: " << distant << ", moves " << mon.get_moves());
        }
    }
}

/// What the spore hit on the survivor and the two needle attacks do, per trial.
auto survivor_hits(const native_saves& saves) -> void {
    arena(saves, "t_dirt");
    auto& who = get_avatar();
    who.worn.clear();
    const auto trials = 4000;
    auto parts = std::map<std::string, int>{};
    auto fe = fungal_effects(*g, get_map());
    for (auto i = 0; i < trials; ++i) {
        fe.fungalize(who.bub_pos(), nullptr, 0.0);
        for (const auto& bp : who.get_all_body_parts()) {
            if (who.has_effect(efftype_id("spores"), bp.id())) { parts[bp.id().str()]++; }
        }
        who.clear_effects();
    }
    for (const auto& [part, n] : parts) { WARN("spores on " << part << " " << n << "/" << trials); }
    struct needle {
        std::string name;
        std::string mon;
        bool (*attack)(monster*);
    };
    for (const auto& row :
         {needle{"FUNGUS_INJECT", "mon_fungal_tendril", &mattack::fungus_inject},
          needle{"FUNGUS_BRISTLE", "mon_fungal_hedgerow", &mattack::fungus_bristle}}) {
        arena(saves, "t_dirt");
        who.worn.clear();
        auto& mon = spawn(row.mon, point(1, 0));
        auto infected = 0;
        auto hurt = 0;
        auto lowest = 1000;
        auto highest = 0;
        auto duration = 0;
        for (auto i = 0; i < trials; ++i) {
            who.clear_effects();
            who.set_all_parts_hp_to_max();
            auto before = 0;
            for (const auto& bp : who.get_all_body_parts()) { before += who.get_part_hp_cur(bp); }
            mon.set_moves(100);
            mon.set_dest(who.bub_pos());
            row.attack(&mon);
            auto after = 0;
            for (const auto& bp : who.get_all_body_parts()) { after += who.get_part_hp_cur(bp); }
            if (after < before) {
                ++hurt;
                lowest = std::min(lowest, before - after);
                highest = std::max(highest, before - after);
            }
            if (who.has_effect(efftype_id("fungus"))) {
                ++infected;
                duration = to_seconds<int>(who.get_effect_dur(efftype_id("fungus")));
            }
        }
        WARN(
            row.name << " unarmored: hurt " << hurt << "/" << trials << " damage " << lowest << ".."
                     << highest << " infected " << infected << " effect seconds " << duration);
    }
    who.clear_effects();
    who.set_all_parts_hp_to_max();
}

/// One attack of one monster, saved before and after.
auto scene(
    const native_saves& saves, const std::string& stage, const std::string& id,
    const std::string& ground, const point& offset, const std::function<auto(monster&)->bool>& act)
    -> void {
    arena(saves, ground);
    auto& mon = spawn(id, offset);
    mon.set_moves(100);
    census(stage + "_before");
    saves.capture(stage + "_before");
    const auto result = act(mon);
    g->cleanup_dead();
    census(stage + "_after returned " + std::to_string(result));
    get_avatar().set_moves(0);
    saves.capture(stage + "_after");
}

/// Measure every fungal attack and the fungus death of BN: spores, fungal haze, needles, growth,
/// walls, hedgerows, trails and terrain conversion. Each attacker is saved before and after one
/// use, so CRT can import the state and compare the result. A pinned seed fixes the frequencies.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_combat_fungal_attacks", "[.][crt_native_combat_fungal_attacks]") {
    // The test runner does not fill these from the balance options, as the game does.
    options_manager::cache_balance_options();
    arena(*this, "t_dirt");
    const auto roll = rng_scope{2654435761U};
    WARN("options young_allowed "
         << fungal_opt.young_allowed << " flat " << fungal_opt.spread_on_flat_tiles_allowed
         << " base " << fungal_opt.young_spawn_base_rate << " divider "
         << fungal_opt.young_spawn_bubble_creatures_divider << " chance " << fungal_opt.spore_chance
         << " threshold " << fungal_opt.spore_creatures_threshold);
    conversions(*this);
    spore_counts(*this);
    survivor_hits(*this);

    scene(*this, "spores", "mon_fungaloid", "t_dirt", point(2, 0), [](monster& m) {
        return mattack::fungus(&m);
    });
    scene(*this, "haze", "mon_fungal_blossom", "t_dirt", point(5, 0), [](monster& m) {
        return mattack::fungus_haze(&m);
    });
    scene(*this, "big_blossom", "mon_fungaloid_seeder", "t_dirt", point(5, 0), [](monster& m) {
        return mattack::fungus_big_blossom(&m);
    });
    scene(*this, "big_blossom_fire", "mon_fungaloid_seeder", "t_dirt", point(5, 0), [](monster& m) {
        get_map().add_field(m.bub_pos() + point(3, 3), field_type_id("fd_fire"), 1);
        return mattack::fungus_big_blossom(&m);
    });
    scene(*this, "inject", "mon_fungal_tendril", "t_dirt", point(1, 0), [](monster& m) {
        return mattack::fungus_inject(&m);
    });
    scene(*this, "bristle", "mon_fungal_hedgerow", "t_dirt", point(1, 0), [](monster& m) {
        m.set_dest(get_avatar().bub_pos());
        return mattack::fungus_bristle(&m);
    });
    scene(*this, "growth", "mon_fungaloid_young", "t_dirt", point(5, 0), [](monster& m) {
        return mattack::fungus_growth(&m);
    });
    scene(*this, "sprout", "mon_fungaloid_queen", "t_dirt", point(5, 0), [](monster& m) {
        return mattack::fungus_sprout(&m);
    });
    scene(*this, "sprout_push", "mon_fungaloid_queen", "t_dirt", point(1, 0), [](monster& m) {
        return mattack::fungus_sprout(&m);
    });
    scene(*this, "fortify_near", "mon_fungaloid_tower", "t_dirt", point(2, 0), [](monster& m) {
        return mattack::fungus_fortify(&m);
    });
    scene(*this, "fortify_far", "mon_fungaloid_tower", "t_dirt", point(6, 0), [](monster& m) {
        const auto first = mattack::fungus_fortify(&m);
        // The hedgerows now exist, so the second use reaches for the survivor.
        m.set_moves(100);
        return mattack::fungus_fortify(&m) && first;
    });
    scene(*this, "trail", "mon_spider_fungus", "t_dirt", point(5, 0), [](monster& m) {
        return mattack::fungal_trail(&m);
    });
    scene(*this, "plant", "mon_spore", "t_dirt", point(5, 0), [](monster& m) {
        return mattack::plant(&m);
    });
    scene(*this, "death", "mon_fungaloid", "t_dirt", point(3, 0), [](monster& m) {
        m.die(nullptr);
        return true;
    });
    scene(*this, "resist", "mon_fungaloid", "t_dirt", point(1, 0), [](monster& m) {
        get_avatar().set_mutation(trait_id("M_IMMUNE"));
        return mattack::fungus(&m);
    });
}

} // namespace
#endif
