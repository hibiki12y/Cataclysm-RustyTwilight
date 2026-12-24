#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "game.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "mongroup.h"
#    include "monster.h"
#    include "monstergenerator.h"
#    include "native_saves.h"
#    include "overmap/overmap.h"
#    include "overmap/overmapbuffer.h"
#    include "type_id.h"

#    include <map>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Count the living monsters by type and print them with their horde setting.
auto census(const std::string& when) -> int {
    auto counts = std::map<std::string, int>{};
    auto total = 0;
    for (auto& m : g->all_monsters()) {
        ++counts[m.type->id.str()];
        ++total;
    }
    for (const auto& [id, n] : counts) { WARN(when << " monster " << id << " x" << n); }
    WARN(when << " total " << total);
    return total;
}

/// Print every field of the groups that BN keeps on one submap.
auto show_groups(const std::string& when, const tripoint_abs_sm& p) -> int {
    const auto groups = ACTIVE_OVERMAP_BUFFER.groups_at(p);
    for (const auto* mg : groups) {
        WARN(
            when << " group " << mg->type.str() << " sm " << mg->abs_pos.x() << ","
                 << mg->abs_pos.y() << "," << mg->abs_pos.z() << " radius " << mg->radius
                 << " population " << mg->population << " target " << mg->target.x() << ","
                 << mg->target.y() << " interest " << mg->interest << " horde " << mg->horde
                 << " behaviour '" << mg->horde_behaviour << "' diffuse " << mg->diffuse
                 << " dying " << mg->dying << " monsters " << mg->monsters.size());
    }
    return static_cast<int>(groups.size());
}

struct group_spec {
    std::string type;
    point offset;
    int population = 0;
    bool horde = false;
    std::string behaviour;
    int interest = 0;
    bool with_monsters = false;
};

/// Put one group of radius 1 at an offset in submaps from the player.
auto place(const tripoint_abs_sm& center, const group_spec& spec) -> tripoint_abs_sm {
    const auto at = center + point_rel_sm(spec.offset.x, spec.offset.y);
    auto group = mongroup(mongroup_id(spec.type), at, 1, spec.population);
    group.horde = spec.horde;
    group.horde_behaviour = spec.behaviour;
    group.interest = spec.interest;
    group.target = spec.horde ? center + point_rel_sm(1, 2) : tripoint_abs_sm();
    if (spec.with_monsters) {
        for (const auto* id : {"mon_zombie", "mon_zombie_fat", "mon_zombie_tough"}) {
            group.monsters.emplace_back(mtype_id(id));
        }
        group.monsters.back().set_hp(17);
    }
    REQUIRE(ACTIVE_OVERMAP_BUFFER.create_horde(group) != nullptr);
    return at;
}

/// Save groups that are far away and groups that are inside the bubble, let BN
/// spawn the near ones and spawn again. This shows which fields a saved group
/// keeps, how many monsters one population gives and that a spawned group is
/// empty afterwards.
TEST_CASE_METHOD(native_saves, "rusty_twilight_horde", "[.][crt_native_overmap_horde]") {
    prepare("CRT Horde", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto center = project_to<coords::sm>(who.abs_pos());
    auto& om = ACTIVE_OVERMAP_BUFFER.get(point_abs_om());
    om.clear_mon_groups();
    g->clear_zombies();
    WARN("player sm " << center.x() << "," << center.y() << " half mapsize " << g_half_mapsize);

    const auto far = std::array{
        group_spec{
            .type = "GROUP_ZOMBIE",
            .offset = point(30, 0),
            .population = 12,
            .horde = true,
            .behaviour = "roam",
            .interest = 60},
        group_spec{
            .type = "GROUP_ZOMBIE",
            .offset = point(0, 30),
            .horde = true,
            .behaviour = "city",
            .interest = 40,
            .with_monsters = true},
        group_spec{.type = "GROUP_BEE", .offset = point(30, 30), .population = 10}};
    for (const auto& spec : far) { CHECK(show_groups("far", place(center, spec)) == 1); }
    capture("far");

    om.clear_mon_groups();
    const auto near = std::array{
        group_spec{
            .type = "GROUP_BEE",
            .offset = point(3, 0),
            .population = 10,
            .horde = true,
            .behaviour = "roam",
            .interest = 50},
        group_spec{
            .type = "GROUP_ZOMBIE",
            .offset = point(0, 3),
            .horde = true,
            .behaviour = "city",
            .interest = 40,
            .with_monsters = true},
        group_spec{
            .type = "GROUP_ZOMBIE",
            .offset = point(-3, 0),
            .population = 12,
            .horde = true,
            .behaviour = "roam",
            .interest = 60}};
    for (const auto& spec : near) { show_groups("arrive", place(center, spec)); }
    REQUIRE(census("arrive") == 0);
    capture("arrive");

    {
        const auto roll = rng_scope{2654435761U};
        here.spawn_monsters(true);
    }
    const auto first = census("spawned");
    for (const auto& spec : near) {
        CHECK(show_groups("spawned", center + point_rel_sm(spec.offset.x, spec.offset.y)) == 0);
    }
    for (auto& m : g->all_monsters()) {
        const auto sm = project_to<coords::sm>(m.abs_pos());
        WARN(
            "spawned at " << m.type->id.str() << " sm offset " << sm.x() - center.x() << ","
                          << sm.y() - center.y() << " hp " << m.get_hp() << " wander "
                          << m.wandf);
    }
    here.spawn_monsters(true);
    CHECK(census("spawned again") == first);
    capture("spawned");

    // One population, several seeds: the number that appears depends on the rolls.
    for (auto seed = 1U; seed <= 8U; ++seed) {
        const auto value = seed * 2654435761U;
        for (const auto population : {1, 2, 10, 40}) {
            g->clear_zombies();
            om.clear_mon_groups();
            const auto roll = rng_scope{value};
            place(
                center, {.type = "GROUP_ZOMBIE",
                         .offset = point(3, 0),
                         .population = population,
                         .horde = true,
                         .behaviour = "roam",
                         .interest = 50});
            here.spawn_monsters(true);
            auto n = 0;
            for (auto& m : g->all_monsters()) {
                (void)m;
                ++n;
            }
            WARN("seed " << value << " GROUP_ZOMBIE population " << population << " spawns " << n);
        }
    }
    for (const auto population : {1, 2, 3, 10, 11}) {
        g->clear_zombies();
        om.clear_mon_groups();
        place(
            center, {.type = "GROUP_BEE",
                     .offset = point(3, 0),
                     .population = population,
                     .horde = true,
                     .behaviour = "roam",
                     .interest = 50});
        here.spawn_monsters(true);
        auto n = 0;
        for (auto& m : g->all_monsters()) {
            (void)m;
            ++n;
        }
        WARN("GROUP_BEE population " << population << " spawns " << n);
    }
}

} // namespace
#endif
