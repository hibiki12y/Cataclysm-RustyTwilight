#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../player_helpers.h"
#    include "activity_actor_definitions.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "construction.h"
#    include "construction_partial.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "native_saves.h"
#    include "player_activity.h"
#    include "requirements.h"
#    include "trap.h"
#    include "type_id.h"

#    include <memory>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// The steps of place_construction after its menu: a record with counter 0, the unfinished trap
/// if the tile has none, and the components moved from the pack into the record.
auto start_site(const std::string& id, const tripoint_bub_ms& p) -> void {
    auto& here = get_map();
    auto& who = get_avatar();
    const auto& plan = construction_str_id(id).obj();
    auto pc = std::make_unique<partial_con>(p, here.get_bound_dimension());
    pc->id = plan.id.id();
    pc->counter = 0;
    if (here.tr_at(p).loadid == tr_null) {
        here.trap_set(p, trap_str_id("tr_unfinished_construction"));
    }
    for (const auto& group : plan.requirements->get_components()) {
        auto used = who.consume_items(group, 1, is_crafting_component);
        REQUIRE_FALSE(used.empty());
        for (auto& it : used) { pc->components.push_back(std::move(it)); }
    }
    here.partial_con_set(p, std::move(pc));
}

/// Count 2x4 boards and nails on the ground near the survivor and in the pack.
auto materials(const tripoint_bub_ms& center) -> std::string {
    auto& here = get_map();
    const auto board = itype_id("2x4");
    auto boards = get_avatar().charges_of(board) + get_avatar().amount_of(board);
    auto nails = get_avatar().charges_of(itype_id("nail"));
    for (const auto& p : here.points_in_radius(center, 6)) {
        for (const auto* const it : here.i_at(p)) {
            if (it->typeId() == itype_id("2x4")) { ++boards; }
            if (it->typeId() == itype_id("nail")) { nails += it->charges; }
        }
    }
    return "2x4 " + std::to_string(boards) + " nail " + std::to_string(nails);
}

/// Three unfinished constructions as BN keeps them: a half wall, spikes in a pit (no unfinished
/// trap, because the pit is a trap already) and a grave, for which CRT has no plan. Save them,
/// finish the wall with the real activity, then rebuild it and cancel it. place_construction and
/// iexamine::trap ask for keys, so their lines are repeated here.
TEST_CASE_METHOD(native_saves, "rusty_twilight_construction", "[.][crt_native_construction]") {
    prepare("CRT Builder");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    who.set_skill_level(skill_id("fabrication"), 2);
    REQUIRE_FALSE(who.wear_item(item::spawn("duffelbag"), false));
    const auto at = who.bub_pos();
    const auto wall = at + point_east;
    const auto pit = at + point_north;
    const auto grave = at + point_west;
    here.ter_set(pit, ter_id("t_pit"));
    here.furn_set(grave, furn_id("f_coffin_c"));
    const auto give = [&](const std::string& id, const int n) {
        if (item::spawn(id)->count_by_charges()) {
            who.i_add(item::spawn(id, calendar::turn, n));
            return;
        }
        for (auto i = 0; i < n; ++i) { who.i_add(item::spawn(id)); }
    };
    const auto give_wall = [&]() {
        give("2x4", 10);
        give("nail", 20);
    };
    const auto report = [&](const std::string& stage, const tripoint_bub_ms& p) {
        auto* const pc = here.partial_con_at(p);
        if (pc == nullptr) {
            WARN(stage << " no record at " << (p - at).x() << "," << (p - at).y());
            return;
        }
        auto parts = std::string{};
        for (const auto* const it : pc->components) {
            parts += " " + it->typeId().str() + ":" + std::to_string(it->charges);
        }
        WARN(
            stage << " site " << (p - at).x() << "," << (p - at).y() << " " << pc->id->id.str()
                  << " counter " << pc->counter << " trap " << here.tr_at(p).id.str() << " ter "
                  << here.ter(p).id().str() << " parts" << parts);
    };

    give_wall();
    start_site("constr_wall_half", wall);
    report("started", wall);
    capture("construction_started");

    give("pointy_stick", 4);
    give("rock", 20);
    start_site("constr_pit_spiked", pit);
    start_site("constr_grave", grave);
    here.partial_con_at(wall)->counter = 5'000'000;
    here.partial_con_at(pit)->counter = 2'500'000;
    here.partial_con_at(grave)->counter = 1'000'000;
    CHECK(here.tr_at(pit).id != trap_str_id("tr_unfinished_construction"));
    for (const auto& p : {wall, pit, grave}) { report("half", p); }
    const auto half = materials(at);
    WARN("materials outside the records " << half);
    capture("construction_half");

    const auto& plan = construction_str_id("constr_wall_half").obj();
    const auto total = std::max(1, plan.adjusted_time());
    who.assign_activity(std::make_unique<player_activity>(
        std::make_unique<construction_activity_actor>(map_local_to_abs(here, wall))));
    const auto left = who.activity->get_moves_left();
    WARN("wall total moves " << total << " left at counter 5000000 " << left);
    CHECK(left == static_cast<int>(total - 5'000'000 / 10'000'000.0 * total));
    process_activity(who);
    CHECK(here.partial_con_at(wall) == nullptr);
    CHECK(here.tr_at(wall).is_null());
    CHECK(here.ter(wall) == ter_id("t_wall_half"));
    CHECK(materials(at) == half);
    WARN("finished ter " << here.ter(wall).id().str() << " materials " << materials(at));
    capture("construction_finished");

    here.ter_set(wall, ter_id("t_floor"));
    give_wall();
    start_site("constr_wall_half", wall);
    here.partial_con_at(wall)->counter = 5'000'000;
    const auto under_before = here.i_at(at).size();
    REQUIRE(under_before == 0);
    const auto moves = who.get_moves();
    here.disarm_trap(wall);
    for (auto& it : here.partial_con_at(wall)->components.clear()) {
        here.add_item_or_charges(who.bub_pos(), std::move(it));
    }
    here.partial_con_remove(wall);
    auto under = std::string{};
    for (const auto* const it : here.i_at(at)) {
        under += " " + it->typeId().str() + ":" + std::to_string(it->charges);
    }
    WARN(
        "cancelled: moves spent " << moves - who.get_moves() << " trap "
                                  << here.tr_at(wall).id.str() << " under the survivor" << under);
    CHECK(here.tr_at(wall).is_null());
    report("cancelled", pit);
    report("cancelled", grave);
    capture("construction_cancelled");
}

} // namespace
#endif
