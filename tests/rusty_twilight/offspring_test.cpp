#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <algorithm>
#    include <array>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Capture the live parent and the ordinary creatures that replace it.
/// A sealed room permits one child. Blobs inherit speed and allegiance,
/// while worms, cockroaches and rats start from their own definitions.
TEST_CASE_METHOD(native_saves, "rusty_twilight_death_spawns", "[.][crt_native_death_spawns]") {
    prepare("CRT Split", point(6, 6));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    // A cut can finish even the armored parent when CRT resumes this save.
    REQUIRE_FALSE(who.wield(item::spawn("katana")));
    auto& here = get_map();
    const auto at = who.bub_pos() + point_east;
    struct sample {
        std::string stage;
        std::string parent;
        std::string child;
        int count;
        int side = 0;
        bool sealed = false;
    };
    const auto cases = std::array{
        sample{.stage = "worm", .parent = "mon_worm", .child = "mon_halfworm", .count = 2},
        sample{.stage = "rats", .parent = "mon_rat_king", .child = "mon_sewer_rat", .count = 7},
        sample{.stage = "sealed",
               .parent = "mon_graboid",
               .child = "mon_halfworm",
               .count = 1,
               .sealed = true},
        sample{.stage = "split", .parent = "mon_blob_large", .child = "mon_blob_small", .count = 2},
        sample{.stage = "ally",
               .parent = "mon_blob",
               .child = "mon_blob_small",
               .count = 2,
               .side = -1},
        sample{.stage = "truce",
               .parent = "mon_blob",
               .child = "mon_blob_small",
               .count = 2,
               .side = 9},
        sample{.stage = "glob", .parent = "mon_blob_carpet", .child = "", .count = 0},
        sample{.stage = "nymphs",
               .parent = "mon_pregnant_giant_cockroach",
               .child = "mon_giant_cockroach_nymph",
               .count = 3}};
    for (const auto& row : cases) {
        CAPTURE(row.stage);
        clear_fields(0);
        for (auto dy = -1; dy <= 1; ++dy) {
            for (auto dx = -1; dx <= 1; ++dx) {
                const auto p = at + point(dx, dy);
                if (auto* const old = g->critter_at<monster>(p)) { g->remove_zombie(*old); }
                here.i_clear(p);
                if (p != who.bub_pos()) {
                    here.ter_set(p, ter_id(row.sealed && p != at ? "t_wall" : "t_dirt"));
                }
            }
        }
        here.build_map_cache(0);
        const auto roll = rng_scope{2654435761U};
        auto* const m = g->place_critter_at(mtype_id(row.parent), at);
        REQUIRE(m != nullptr);
        m->no_extra_death_drops = true;
        m->set_hp(1);
        m->set_moves(0);
        m->friendly = row.side;
        capture(row.stage + "_alive");
        {
            const auto death_rng = rng_scope{2654435761U};
            m->set_hp(-7);
            m->die(&who);
            g->cleanup_dead();
        }
        auto children = std::vector<const monster*>{};
        for (const auto& p : here.points_in_radius(at, 1)) {
            if (const auto* const child = g->critter_at<monster>(p)) { children.push_back(child); }
        }
        REQUIRE(std::ssize(children) == row.count);
        if (!children.empty()) {
            REQUIRE(g->critter_at<monster>(at) != nullptr);
            for (const auto* const child : children) {
                CHECK(child->type->id == mtype_id(row.child));
                CHECK(child->friendly == row.side);
                if (row.child == "mon_blob_small") {
                    CHECK(child->get_hp() == child->get_speed_base());
                    CHECK(child->get_hp() == (row.stage == "split" ? 48 : 28));
                }
            }
        }
        if (row.stage == "glob" || row.child == "mon_blob_small") {
            const auto items = here.i_at(at);
            REQUIRE(items.size() == 1);
            REQUIRE((*items.begin())->typeId() == itype_id("slime_scrap"));
            REQUIRE((*items.begin())->charges == (row.count == 0 ? 3 : 1));
        }
        capture(row.stage);
    }
}

} // namespace
#endif
